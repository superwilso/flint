//! The window's two sets of colours.
//!
//! They are Cinder's, because Flint is a tool for Cinder's device: the player's warm near-black
//! ground, off-white ink and one orange, and a paper version of the same for a light desktop. The
//! orange means one thing on this window, bytes about to be written, so it is the next step, the
//! part of a meter a copy would add and the progress bar, and nothing else.

/// A colour in the order everyone writes one: `0xRRGGBB`. The Win32 backend reverses it, because
/// `COLORREF` is `0x00BBGGRR` and that is the backend's problem, not this layer's.
pub const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
}

pub const fn r_of(c: u32) -> u8 {
    (c >> 16) as u8
}
pub const fn g_of(c: u32) -> u8 {
    (c >> 8) as u8
}
pub const fn b_of(c: u32) -> u8 {
    c as u8
}

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub bg: u32,
    /// The strip the places are listed in.
    pub rail: u32,
    pub panel: u32,
    /// The place on show, in the rail.
    pub selected: u32,
    /// The outline of a field, of a card with nothing in it yet and of an empty log.
    pub border: u32,
    pub text: u32,
    pub dim: u32,
    pub placeholder: u32,
    pub accent: u32,
    pub accent_text: u32,
    pub accent_down: u32,
    /// What a volume already holds, in a meter: it is real, and it is not this copy.
    pub meter_have: u32,
    pub button: u32,
    /// A tick, a chosen segment and the keyboard's ring.
    pub check: u32,
    pub disabled: u32,
    pub disabled_text: u32,
    pub trough: u32,
    pub log_bg: u32,
    pub log_text: u32,
    pub rule: u32,
    /// Something wrong with a file (lossy, damaged), something worth a look, and all clear.
    pub warn: u32,
    pub caution: u32,
    pub ok: u32,
}

impl Theme {
    pub const fn light() -> Theme {
        Theme {
            bg: rgb(0xF6, 0xF3, 0xEE),
            rail: rgb(0xEC, 0xE8, 0xE1),
            panel: rgb(0xFF, 0xFF, 0xFF),
            selected: rgb(0xDB, 0xD5, 0xC9),
            border: rgb(0xCF, 0xC8, 0xBB),
            text: rgb(0x1C, 0x1A, 0x17),
            dim: rgb(0x5B, 0x56, 0x4E),
            placeholder: rgb(0x6E, 0x68, 0x5F),
            accent: rgb(0xF4, 0x65, 0x1F),
            accent_text: rgb(0x1A, 0x0A, 0x02),
            accent_down: rgb(0xD6, 0x55, 0x17),
            meter_have: rgb(0x6F, 0x68, 0x5F),
            button: rgb(0xE4, 0xDF, 0xD5),
            check: rgb(0x1C, 0x1A, 0x17),
            disabled: rgb(0xEE, 0xEB, 0xE5),
            disabled_text: rgb(0x9C, 0x96, 0x8C),
            trough: rgb(0xE2, 0xDD, 0xD3),
            log_bg: rgb(0xFF, 0xFF, 0xFF),
            log_text: rgb(0x46, 0x42, 0x3B),
            rule: rgb(0xE2, 0xDD, 0xD3),
            warn: rgb(0xB3, 0x2E, 0x14),
            caution: rgb(0x8A, 0x52, 0x00),
            ok: rgb(0x22, 0x68, 0x3F),
        }
    }

    /// The player's own colours (`flint_core::palette::CINDER`, with its amber accent).
    pub const fn dark() -> Theme {
        Theme {
            bg: rgb(0x0D, 0x0C, 0x0B),
            rail: rgb(0x15, 0x13, 0x11),
            panel: rgb(0x17, 0x15, 0x13),
            selected: rgb(0x2B, 0x26, 0x20),
            border: rgb(0x3A, 0x35, 0x2E),
            text: rgb(0xEC, 0xE7, 0xDF),
            dim: rgb(0x9D, 0x97, 0x8F),
            placeholder: rgb(0x8A, 0x84, 0x7C),
            accent: rgb(0xF4, 0x65, 0x1F),
            accent_text: rgb(0x1A, 0x0A, 0x02),
            accent_down: rgb(0xD6, 0x55, 0x17),
            meter_have: rgb(0x8A, 0x83, 0x7A),
            button: rgb(0x26, 0x22, 0x1E),
            check: rgb(0xEC, 0xE7, 0xDF),
            disabled: rgb(0x17, 0x15, 0x13),
            disabled_text: rgb(0x6B, 0x65, 0x5E),
            trough: rgb(0x26, 0x22, 0x1E),
            log_bg: rgb(0x15, 0x13, 0x11),
            log_text: rgb(0xB9, 0xB3, 0xAA),
            rule: rgb(0x22, 0x1F, 0x1B),
            warn: rgb(0xFF, 0x8A, 0x6A),
            caution: rgb(0xE8, 0xA8, 0x4A),
            ok: rgb(0x6C, 0xC7, 0x95),
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Theme::light()
    }
}
