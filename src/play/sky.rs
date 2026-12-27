//! The sky over Play's floor: its colours, where the sun stands, and the light that everything has under it.

use crate::look;
use crate::pathtrace::Lighting;
use crate::render::{Air, LIGHT};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sky {
    #[default]
    Daylight,
    Sunset,
    Cloudy,
    Night,
    /// The one colour all round that there was before.
    Plain,
}

/// The sun low over the floor, a little to the left ahead of where cars start.
const LOW: [f32; 3] = [-0.62, -0.36, -0.7];

impl Sky {
    pub const ALL: [Sky; 5] = [Sky::Daylight, Sky::Sunset, Sky::Cloudy, Sky::Night, Sky::Plain];

    pub fn name(self) -> &'static str {
        match self {
            Sky::Daylight => "Daylight",
            Sky::Sunset => "Sunset",
            Sky::Cloudy => "Cloudy",
            Sky::Night => "Night",
            Sky::Plain => "Plain",
        }
    }

    pub fn tip(self) -> &'static str {
        match self {
            Sky::Daylight => "A blue sky with a few clouds",
            Sky::Sunset => "The sun stands low, and shadows are long",
            Sky::Cloudy => "Grey clouds and soft shadows",
            Sky::Night => "The moon and stars; lamps and glowing bricks light up what is round them",
            Sky::Plain => "One colour all round, without a sky",
        }
    }

    pub fn read(s: &str) -> Option<Sky> {
        Sky::ALL.into_iter().find(|k| k.name().eq_ignore_ascii_case(s))
    }

    /// The one that was chosen last.
    pub fn kept(settings: &serde_json::Value) -> Sky {
        settings.get("play_sky").and_then(|v| v.as_str()).and_then(Sky::read).unwrap_or_default()
    }

    pub fn keep(self) {
        let mut s = crate::load_settings();
        s["play_sky"] = serde_json::json!(self.name().to_lowercase());
        crate::save_settings(&s);
    }

    /// The light of a photo-real picture under it.
    pub fn light(self) -> Lighting {
        match self {
            Sky::Daylight => Lighting::Daylight,
            Sky::Sunset => Lighting::Sunset,
            Sky::Cloudy => Lighting::Cloudy,
            Sky::Night => Lighting::Night,
            Sky::Plain => Lighting::Studio,
        }
    }

    /// The sky for that light.
    pub fn of(l: Lighting) -> Sky {
        Sky::ALL.into_iter().find(|s| s.light() == l).unwrap_or(Sky::Plain)
    }

    /// The floor's colour, that of the sky at the horizon, and the rest of it. `dark`: the program's own colours are.
    pub fn look(self, dark: bool) -> ([f32; 3], [f32; 3], Air) {
        let floor = [0.74, 0.76, 0.79];
        let open = Air { open: true, ..Air::NONE };
        match self {
            Sky::Daylight => (floor, [0.76, 0.87, 0.95], Air { top: [0.20, 0.47, 0.84], disc: [1.0, 0.98, 0.88], wide: 0.9994, cloud: [0.98, 0.985, 1.0], clouds: 0.36, ..open }),
            Sky::Sunset => (
                floor,
                [0.98, 0.66, 0.42],
                Air { sun: LOW, top: [0.24, 0.27, 0.50], disc: [1.0, 0.86, 0.56], wide: 0.9988, cloud: [0.95, 0.55, 0.44], clouds: 0.38, bright: [1.02, 0.82, 0.68], shadow: 0.56, ..open },
            ),
            Sky::Cloudy => (floor, [0.80, 0.83, 0.86], Air { top: [0.60, 0.65, 0.70], cloud: [0.72, 0.75, 0.79], clouds: 0.72, bright: [0.88, 0.90, 0.93], shadow: 0.82, ..open }),
            Sky::Night => (
                floor,
                [0.075, 0.10, 0.19],
                Air { top: [0.012, 0.02, 0.065], stars: 0.95, disc: [0.93, 0.95, 1.0], wide: 0.9992, cloud: [0.10, 0.12, 0.20], clouds: 0.26, bright: [0.30, 0.35, 0.50], shadow: 0.66, ..open },
            ),
            Sky::Plain => (if dark { [0.43, 0.46, 0.52] } else { floor }, look::viewport_rgb(dark), Air::NONE),
        }
    }
}

/// Where the sun of that light stands in Play.
pub fn sun(l: Lighting) -> [f32; 3] {
    if l == Lighting::Sunset { LOW } else { LIGHT }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daylight_comes_first_and_every_sky_has_its_light() {
        assert_eq!(Sky::kept(&serde_json::json!({})), Sky::Daylight);
        assert_eq!(Sky::kept(&serde_json::json!({ "play_sky": "night" })), Sky::Night);
        assert_eq!(Sky::kept(&serde_json::json!({ "play_sky": "pink" })), Sky::Daylight);
        for s in Sky::ALL {
            assert_eq!((Sky::read(&s.name().to_lowercase()), Sky::of(s.light())), (Some(s), s));
            let (_, _, air) = s.look(false);
            assert_eq!(air.open, s != Sky::Plain);
            assert!(air.sun[1] < -0.2, "the sun is over the floor");
        }
    }
}
