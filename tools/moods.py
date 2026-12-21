"""Private worker for flint moods. No model download or network requests."""
import argparse
import concurrent.futures
import hashlib
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import time
import zlib

import numpy as np

VERSION = b"CMOOD001VE12P001"
# VE12P001 identifies these exact audio weights, preprocessing and six authored presets.
MODEL = "8ab03373ced4e37538e43f7a757ee030e62eaa21801bef793e8256fe1496f697"
PRESETS = "b39957a2c466316455682ff345e9165f3a68f3d082406f02ced402b2d0e5777e"


def verified(path, digest):
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError(f"{path.name} does not match the VE12P001 revision")
    return data


def atomic(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = tempfile.NamedTemporaryFile(dir=path.parent, delete=False)
    try:
        with tmp:
            tmp.write(data)
            tmp.flush()
            os.fsync(tmp.fileno())
        os.replace(tmp.name, path)
    finally:
        Path(tmp.name).unlink(missing_ok=True)


def compact(v, presets):
    # Rank each mood independently. Preserve the 128 leading components for
    # the player's cosine comparison. The full vector stays on the PC.
    v = v.astype('f8')
    v /= np.linalg.norm(v)
    scores = np.rint(np.clip(v @ presets.T, -1, 1) * 32767).astype('<i2')
    peak = np.max(abs(v[:128]))
    if not np.isfinite(peak) or peak == 0:
        raise ValueError("invalid embedding")
    return scores.tobytes() + np.rint(v[:128] * 127 / peak).astype('i1').tobytes()


def recording_id(content):
    """The same audio identity is used by the index and the transfer pilot."""
    return hashlib.sha256(content.encode()).digest()[:16]


def index(rows):
    body = b''.join(key + rows[key] for key in sorted(rows))
    return struct.pack('<16sII', VERSION, len(rows), zlib.adler32(body)) + body


def encoder(model):
    import imageio_ffmpeg
    import onnxruntime as ort
    ff = imageio_ffmpeg.get_ffmpeg_exe()
    opts = ort.SessionOptions()
    opts.intra_op_num_threads = 1
    session = ort.InferenceSession(model, sess_options=opts, providers=['CPUExecutionProvider'])

    def encode(path):
        # Stream mono 32 kHz in 10 s windows, dropping a tail shorter than
        # two seconds. Limit long recordings to their first ten minutes.
        cmd = [ff, '-nostdin', '-loglevel', 'error', '-threads', '1', '-protocol_whitelist', 'file',
               '-i', str(path.resolve()), '-vn', '-t', '600', '-ac', '1', '-ar', '32000', '-f', 'f32le', '-']
        chunks = []
        with subprocess.Popen(cmd, stdout=subprocess.PIPE) as proc:
            try:
                while True:
                    x = np.frombuffer(proc.stdout.read(320000 * 4), dtype='<f4')
                    if len(x) < 64000:
                        break
                    chunks.append(session.run(None, {'audio_32k': x[None]})[0][0])
            finally:
                proc.stdout.close()
            if proc.wait() or not chunks:
                raise ValueError("decode failed or less than two seconds of audio")
        vec = np.mean(chunks, axis=0)
        norm = np.linalg.norm(vec)
        if vec.shape != (512,) or not np.isfinite(norm) or norm == 0:
            raise ValueError("invalid model output")
        return (vec / norm).astype('<f4')
    return encode


def cached(blob, key):
    try:
        with blob.open('rb') as f:
            data = f.read(16 + 16 + 512 * 4 + 32 + 1)
    except FileNotFoundError:
        return None
    if (len(data) != 2112 or data[:32] != VERSION + key
            or hashlib.sha256(data[:-32]).digest() != data[-32:]):
        return None
    v = np.frombuffer(data[32:-32], '<f4')
    return v if abs(np.linalg.norm(v) - 1) < 1e-5 else None


def cancelled():
    stop = os.getenv('FLINT_MOOD_STOP')
    return bool(stop and Path(stop).exists())


def analyse(args, files, presets, model):
    start = time.monotonic()
    directory = args.cache / VERSION[8:].decode()
    rows, todo = {}, []
    for key, path in files.items():
        blob = directory / (key.hex() + '.vec')
        vec = None if args.rebuild else cached(blob, key)
        if vec is None:
            todo.append((key, path, blob, path.stat()))
        else:
            rows[key] = compact(vec, presets)
    hits = len(rows)
    print(f"{hits} cached, {len(todo)} to analyse", flush=True)
    if todo:
        encode = encoder(model)

        def job(item):
            if cancelled():
                raise RuntimeError("Cancelled")
            key, path, blob, before = item
            vec = encode(path)
            after = path.stat()
            if (before.st_size, before.st_mtime_ns) != (after.st_size, after.st_mtime_ns):
                raise ValueError("audio changed during analysis")
            row = compact(vec, presets)
            payload = VERSION + key + vec.tobytes()
            atomic(blob, payload + hashlib.sha256(payload).digest())
            return row

        # A failed or cancelled run keeps complete cache entries and leaves
        # the previous sidecar in place. Do not queue more work on Ctrl+C.
        pool = concurrent.futures.ThreadPoolExecutor(max_workers=args.jobs)
        failures = 0
        try:
            jobs = {pool.submit(job, item): item for item in todo}
            for future in concurrent.futures.as_completed(jobs):
                if cancelled():
                    raise RuntimeError("Cancelled")
                key, path, _, _ = jobs[future]
                try:
                    rows[key] = future.result()
                except Exception as exc:
                    failures += 1
                    print(f"{path}: {exc}", file=sys.stderr)
                if (len(rows) + failures) % 24 == 0:
                    print(f"{len(rows) + failures}/{len(files)} processed", flush=True)
        finally:
            pool.shutdown(wait=True, cancel_futures=True)
        if failures:
            raise ValueError(f"{failures} failed, previous index preserved")
    data = index(rows)
    if cancelled():
        raise RuntimeError("Cancelled")
    atomic(args.out, data)
    seconds = time.monotonic() - start
    print(f"{len(rows)} tracks, {hits} cached, 0 failed, {len(data)} bytes, {seconds:.2f}s")
    if todo:
        print(f"{len(todo) / max(seconds, .001):.2f} new recordings/s")


def main():
    import io
    parser = argparse.ArgumentParser(prog="flint moods", allow_abbrev=False)
    for flag in ('cache', 'model', 'presets', 'out'):
        parser.add_argument('--' + flag, required=True, type=Path)
    parser.add_argument('--jobs', type=int, choices=range(1, 9), default=2)
    parser.add_argument('--rebuild', action='store_true')
    args = parser.parse_args()
    if args.out.suffix != '.mood' or args.out.is_symlink():
        parser.error("choose a .mood output file")
    if args.out.exists():
        with args.out.open('rb') as f:
            if f.read(8) != VERSION[:8]:
                parser.error("refusing to replace an unrelated file")
    files = {}
    for line in sys.stdin:
        if line == 'END\n':
            break
        content, path = line.rstrip('\n').split('\t', 1)
        key = recording_id(content)
        if key in files or key == bytes(16):
            raise ValueError("duplicate or empty recording identifier")
        files[key] = Path(path)
    else:
        raise ValueError("incomplete recording list")
    if not 1 <= len(files) <= 32768:
        raise ValueError("invalid index size")
    presets = np.load(io.BytesIO(verified(args.presets, PRESETS)), allow_pickle=False).astype('f8')
    presets /= np.linalg.norm(presets, axis=1, keepdims=True)
    analyse(args, files, presets, verified(args.model, MODEL))


if __name__ == '__main__':
    try:
        main()
    except KeyboardInterrupt:
        sys.exit("Cancelled. Rerun the same command to resume.")
    except (ImportError, OSError, ValueError, RuntimeError) as exc:
        sys.exit(str(exc))
