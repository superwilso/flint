//! Flint's library. The command-line tool (`crates/flint`) is a thin layer over this.

/// The plural ending for `n` of something: "1 file", "2 files".
pub fn plural<T: PartialEq + From<u8>>(n: T) -> &'static str {
    if n == T::from(1) {
        ""
    } else {
        "s"
    }
}

pub mod apply;
pub mod autostart;
pub mod backup;
pub mod cache;
pub mod engine;
pub mod flac;
pub mod health;
pub mod http;
pub mod id3;
pub mod lastfm;
pub mod lastfm_sync;
pub mod library;
pub mod likes;
pub mod lint;
pub mod localtime;
pub mod lock;
pub mod lossless;
pub mod lyrics;
pub mod md5;
pub mod musiccenter;
pub mod palette;
pub mod player_net;
pub mod playlists;
pub mod scrobblelog;
pub mod shared;
pub mod smfmf;
pub mod space;
pub mod stats;
pub mod sync;
pub mod tags;
pub mod theme;
pub mod views;
pub mod watch;
pub mod xml;
