//! Away from macOS there is no player in the window: `play` finds none, so the viewer offers to
//! open a video or a song in the system's player instead.

pub struct Player {
    /// Never set: gpui draws video frames on macOS only, so this type has no values here.
    pub frame: Option<gpui::SurfaceSource>,
}

impl Player {
    pub fn play(_url: &str, _authorization: &str, _video: bool) -> Option<Player> {
        None
    }

    pub fn playing(&self) -> bool {
        false
    }

    pub fn failed(&self) -> bool {
        true
    }

    pub fn time(&self) -> (f64, Option<f64>) {
        (0., None)
    }

    pub fn toggle(&mut self) {}

    pub fn seek(&mut self, _seconds: f64) {}

    pub fn pull(&mut self) -> bool {
        false
    }
}
