//! The canvas's rules, with no window. They are the rules the relay's web page draws by, so a
//! library looks the same in the Mac app and in a browser.

pub mod kinds;
pub mod layout;
pub mod model;
pub mod room;
pub mod scene;
pub mod spring;
pub mod text;
pub mod view;

/// Rounds a half up, as the web page's arithmetic does, so both save the same places.
pub fn round(v: f64) -> f64 {
    (v + 0.5).floor()
}

pub fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}
