//! Motion. Everything that moves is a few springs stepped once per frame, so a movement can be
//! sent somewhere else at any moment and keeps its speed.

/// Stiffness and damping.
pub type Feel = (f64, f64);
pub const LAYOUT: Feel = (200., 25.);
pub const FOLLOW: Feel = (640., 38.);
pub const VIEW: Feel = (170., 26.);
/// Critically damped: it arrives without going past.
pub const OPEN: Feel = (210., 29.);

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub x: f64,
    pub v: f64,
    pub to: f64,
    /// How near is near enough to stop.
    pub fine: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Resting,
    Moving,
    /// It came to rest in this step.
    Arrived,
}

/// A few values that move together, such as a card's place, size and opacity.
#[derive(Clone, Debug)]
pub struct Body<const N: usize> {
    pub s: [Spring; N],
    feel: Feel,
    /// Milliseconds to wait before it starts.
    pub wait: f64,
    /// Let go: it coasts and slows, with nowhere to be.
    pub free: bool,
    live: bool,
}

impl<const N: usize> Body<N> {
    pub fn new(start: [f64; N], feel: Feel) -> Self {
        Body { s: start.map(|x| Spring { x, v: 0., to: x, fine: 0.08 }), feel, wait: 0., free: false, live: false }
    }

    pub fn fine(mut self, n: usize, fine: f64) -> Self {
        self.s[n].fine = fine;
        self
    }

    pub fn x(&self, n: usize) -> f64 {
        self.s[n].x
    }

    pub fn to(&self, n: usize) -> f64 {
        self.s[n].to
    }

    pub fn live(&self) -> bool {
        self.live
    }

    /// Heads for new values.
    pub fn aim(&mut self, to: &[(usize, f64)]) {
        self.free = false;
        for (n, v) in to {
            self.s[*n].to = *v;
        }
        self.live = true;
    }

    /// Is at new values at once. Whatever else was moving goes on.
    pub fn jump(&mut self, to: &[(usize, f64)]) {
        for (n, v) in to {
            self.s[*n] = Spring { x: *v, v: 0., to: *v, ..self.s[*n] };
        }
    }

    /// Lets it go at a speed, to coast.
    pub fn coast(&mut self, speed: &[(usize, f64)]) {
        for (n, v) in speed {
            self.s[*n].v = *v;
        }
        self.free = true;
        self.live = true;
    }

    pub fn rest(&mut self) {
        for s in &mut self.s {
            *s = Spring { x: s.to, v: 0., ..*s };
        }
        self.live = false;
        self.free = false;
    }

    /// Moves it on by `dt` seconds. Without `motion` it is where it is going at once.
    pub fn step(&mut self, dt: f64, motion: bool) -> Step {
        if !self.live {
            return Step::Resting;
        }
        if !motion {
            if self.free {
                for s in &mut self.s {
                    s.to = s.x;
                }
            }
            self.wait = 0.;
            self.rest();
            return Step::Arrived;
        }
        let dt = dt.clamp(0., 0.05);
        if self.wait > 0. {
            self.wait -= dt * 1000.;
            return Step::Moving;
        }
        let steps = (dt / 0.004).ceil().max(1.);
        let h = dt / steps;
        let (k, c) = self.feel;
        let mut moving = false;
        for s in &mut self.s {
            if self.free {
                s.x += s.v * dt;
                s.v *= (-4.5 * dt).exp();
                s.to = s.x;
                moving |= s.v.abs() > 14.;
                continue;
            }
            for _ in 0..steps as usize {
                s.v += (-k * (s.x - s.to) - c * s.v) * h;
                s.x += s.v * h;
            }
            moving |= (s.x - s.to).abs() > s.fine || s.v.abs() > s.fine * 30.;
        }
        if moving {
            return Step::Moving;
        }
        self.rest();
        Step::Arrived
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(body: &mut Body<1>, seconds: f64) -> (f64, f64) {
        let (mut low, mut high) = (f64::MAX, f64::MIN);
        for _ in 0..(seconds * 60.) as usize {
            body.step(1. / 60., true);
            low = low.min(body.x(0));
            high = high.max(body.x(0));
        }
        (low, high)
    }

    #[test]
    fn opening_arrives_without_going_past() {
        let mut body = Body::new([0.], OPEN).fine(0, 0.0004);
        body.aim(&[(0, 1.)]);
        let (_, high) = run(&mut body, 2.);
        assert!(high <= 1., "went to {high}");
        assert!(!body.live());
        assert_eq!(body.x(0), 1.);
    }

    #[test]
    fn a_card_settles_a_little_past_and_comes_back() {
        // The layout spring is under-damped: 2·√200 is 28.3 and its damping is 25.
        let mut body = Body::new([0.], LAYOUT);
        body.aim(&[(0, 100.)]);
        let (_, high) = run(&mut body, 3.);
        assert!(high > 100. && high < 103., "went to {high}");
        assert_eq!(body.x(0), 100.);
    }

    #[test]
    fn sent_elsewhere_midway_it_keeps_its_speed() {
        let mut body = Body::new([0.], FOLLOW);
        body.aim(&[(0, 100.)]);
        for _ in 0..3 {
            body.step(1. / 60., true);
        }
        let speed = body.s[0].v;
        assert!(speed > 0.);
        body.aim(&[(0, -50.)]);
        assert_eq!(body.s[0].v, speed);
        run(&mut body, 2.);
        assert_eq!(body.x(0), -50.);
    }

    #[test]
    fn let_go_it_coasts_and_stops_where_it_is() {
        let mut body = Body::new([0.], VIEW);
        body.coast(&[(0, 900.)]);
        run(&mut body, 3.);
        // Each sixtieth of a second it moves by its speed, which then falls by e^-0.075. It is
        // stopped after the 56th, the first that leaves it slower than 14 a second:
        // 15 · (1 − e^-4.2) / (1 − e^-0.075) = 204.48.
        assert!((body.x(0) - 204.48).abs() < 0.01, "at {}", body.x(0));
        assert!(!body.live() && !body.free);
        assert_eq!(body.to(0), body.x(0));
    }

    #[test]
    fn it_waits_its_turn_and_without_motion_does_not() {
        let mut body = Body::new([0.], LAYOUT);
        body.aim(&[(0, 10.)]);
        body.wait = 40.;
        body.step(0.016, true);
        body.step(0.016, true);
        assert_eq!(body.x(0), 0.);
        assert_eq!(body.step(0.016, false), Step::Arrived);
        assert_eq!(body.x(0), 10.);
        assert_eq!(body.step(0.016, false), Step::Resting);
    }
}
