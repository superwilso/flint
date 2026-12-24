//! The keyboard: Tab and Shift+Tab walk the controls in the order they are laid out, which is the
//! order they read; Enter and Space press the one with the ring.

use crate::{actionable, layout, Id, Kind, Model};

/// Every control a press would act on, in the order the keyboard reaches them.
pub fn focus_order(m: &Model, w: i32, h: i32) -> Vec<Id> {
    layout(m, w, h).iter().filter(|wid| actionable(wid)).map(|wid| wid.id).collect()
}

/// Move the ring on one control, or back one. A text field that gets it also gets the typing.
pub fn step(m: &mut Model, w: i32, h: i32, back: bool) {
    let order = focus_order(m, w, h);
    let now = m.focus.map(Id::Field).or(m.kbd);
    let at = now.and_then(|id| order.iter().position(|x| *x == id));
    let n = order.len();
    let next = match at {
        _ if n == 0 => return,
        Some(i) if back => (i + n - 1) % n,
        Some(i) => (i + 1) % n,
        None if back => n - 1,
        None => 0,
    };
    m.kbd = Some(order[next]);
    m.focus = match order[next] {
        Id::Field(f) => Some(f),
        _ => None,
    };
}

/// What Enter or Space would press: the control with the ring, while nothing is being typed into
/// and it can still be pressed.
pub fn target(m: &Model, w: i32, h: i32) -> Option<Id> {
    let id = m.kbd.filter(|_| m.focus.is_none())?;
    layout(m, w, h)
        .iter()
        .any(|wid| wid.id == id && actionable(wid) && !matches!(wid.kind, Kind::Field { .. }))
        .then_some(id)
}
