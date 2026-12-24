//! A job's log, on the pages whose jobs talk a lot.

use super::*;

/// A job log, for the pages whose jobs talk a lot, and Home's plan. `off` is how many
/// lines up from the newest it is scrolled; 0 follows the log as it grows.
pub(crate) fn log_pane(out: &mut Vec<Widget>, log: &[String], empty: &str, at: (i32, i32, i32, i32), off: usize) {
    let (x, y, width, height) = at;
    if height < 40 {
        return;
    }
    if log.is_empty() {
        out.push(w(Id::None, Rect::new(x, y, width, height), Kind::Card { filled: false }, ""));
        out.push(w(Id::None, Rect::new(x + 16, y + 14, width - 32, 20), Kind::Hint, empty));
        return;
    }
    out.push(w(Id::None, Rect::new(x, y, width, height), Kind::LogPane, ""));
    let line_h = 18;
    let visible = ((height - 16) / line_h).max(0) as usize;
    let max = log.len().saturating_sub(visible);
    let first = max - off.min(max);
    let bar_w = if max > 0 { BAR_W + 6 } else { 0 };
    for (i, line) in log.iter().skip(first).take(visible).enumerate() {
        out.push(w(
            Id::None,
            Rect::new(x + 12, y + 8 + i as i32 * line_h, width - 24 - bar_w, line_h),
            Kind::LogLine,
            line.clone(),
        ));
    }
    if max > 0 && visible > 0 {
        scrollbar(out, Area::Log, (x, y + 6, width, visible as i32 * line_h + 4), first, visible, log.len());
    }
}
