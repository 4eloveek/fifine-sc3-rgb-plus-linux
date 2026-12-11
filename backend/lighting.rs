use serde::{Deserialize, Deserializer, Serialize};
use std::{f64::consts::TAU, time::Duration};

type Rgb = [u8; 3];
const DEFAULT_COLOR: Rgb = [255, 120, 0];
pub(crate) const ZONE_COUNT: usize = 12;
pub(crate) type ZoneColors = [Rgb; ZONE_COUNT];
const SPEED_COUNT: usize = 12;
const DEFAULT_SPEEDS: [u8; SPEED_COUNT] = [50; SPEED_COUNT];
pub const BUTTON_FLASH_DURATION: Duration = Duration::from_millis(460);
const BUTTON_FLASH_HOLD: Duration = Duration::from_millis(130);
// Clockwise from 48V, using the physical zone map in docs/rgb-zones.md.
const PERIMETER: [usize; ZONE_COUNT] = [11, 2, 1, 0, 3, 4, 5, 6, 7, 8, 9, 10];
// Column and row in USB zone order. The four middle columns have bottom LEDs only.
const ZONE_GRID: [(u8, u8); ZONE_COUNT] = [
    (5, 2),
    (5, 1),
    (5, 0),
    (5, 3),
    (4, 3),
    (3, 3),
    (2, 3),
    (1, 3),
    (0, 3),
    (0, 2),
    (0, 1),
    (0, 0),
];
const MATRIX_TRACKS: [(f64, f64); 6] = [
    (1.0, 0.08),
    (0.86, 0.93),
    (1.09, 0.52),
    (0.93, 0.30),
    (1.16, 0.81),
    (1.05, 0.57),
];
const MATRIX_TAIL: Rgb = [0, 184, 35];
const MATRIX_HEAD: Rgb = [128, 255, 166];
const COLOR_MATRIX_STEPS_PER_CYCLE: f64 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LightingFrame {
    Global(Rgb),
    Zones(ZoneColors),
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    #[default]
    Static,
    Breathing,
    Rainbow,
    Pulse,
    ColorCycle,
    TwoToneFade,
    TwoToneSwitch,
    DoubleFlash,
    Candle,
    ButtonFlash,
    RgbZones,
    RainbowWave,
    Matrix,
    Ripple,
    ColorMatrix,
}

impl Effect {
    fn speed_index(self) -> Option<usize> {
        match self {
            Self::Static | Self::ButtonFlash | Self::RgbZones => None,
            Self::Breathing => Some(0),
            Self::Rainbow => Some(1),
            Self::Pulse => Some(2),
            Self::ColorCycle => Some(3),
            Self::TwoToneFade => Some(4),
            Self::TwoToneSwitch => Some(5),
            Self::DoubleFlash => Some(6),
            Self::Candle => Some(7),
            Self::RainbowWave => Some(8),
            Self::Matrix => Some(9),
            Self::Ripple => Some(10),
            Self::ColorMatrix => Some(11),
        }
    }

    pub(crate) fn is_zone_animation(self) -> bool {
        matches!(
            self,
            Self::RainbowWave | Self::Matrix | Self::Ripple | Self::ColorMatrix
        )
    }

    pub(crate) fn preset_label(self) -> Option<&'static str> {
        match self {
            Self::RgbZones => Some("RGB Zones"),
            Self::RainbowWave => Some("Rainbow Wave"),
            Self::Matrix => Some("Matrix"),
            Self::Ripple => Some("Ripple"),
            Self::ColorMatrix => Some("Color Matrix"),
            _ => None,
        }
    }
}

fn load_speeds<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[u8; SPEED_COUNT], D::Error> {
    // Older releases saved a prefix of the speeds; keep their original slots.
    let mut speeds = DEFAULT_SPEEDS;
    for (destination, speed) in speeds.iter_mut().zip(Vec::<u8>::deserialize(deserializer)?) {
        *destination = speed.clamp(1, 100);
    }
    Ok(speeds)
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct Lighting {
    pub color: Rgb,
    pub brightness: u8,
    pub effect: Effect,
    #[serde(deserialize_with = "load_speeds")]
    pub speeds: [u8; SPEED_COUNT],
    pub enabled: bool,
    pub secondary_color: Rgb,
    pub button_colors: [Rgb; 4],
    pub zone_colors: ZoneColors,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zone_brightness: Option<[u8; ZONE_COUNT]>,
}

impl Default for Lighting {
    fn default() -> Self {
        Self {
            color: DEFAULT_COLOR,
            brightness: 100,
            effect: Effect::Static,
            speeds: DEFAULT_SPEEDS,
            enabled: true,
            secondary_color: [0, 128, 255],
            button_colors: [[255, 59, 48], [52, 199, 89], [0, 122, 255], [175, 82, 222]],
            zone_colors: [DEFAULT_COLOR; ZONE_COUNT],
            zone_brightness: None,
        }
    }
}

impl Lighting {
    pub fn normalize(&mut self) {
        self.brightness = self.brightness.min(100);
        self.speeds = self.speeds.map(|speed| speed.clamp(1, 100));
        // RGB Zones used the common brightness through 0.2.5. Keep how older
        // saved palettes looked by initializing every zone to that value.
        for level in self
            .zone_brightness
            .get_or_insert([self.brightness; ZONE_COUNT])
        {
            *level = (*level).min(100);
        }
    }

    pub(crate) fn frame(
        &self,
        supports_zones: bool,
        seconds: f64,
        button_flash: Option<(char, Duration)>,
    ) -> LightingFrame {
        let animated = self.effect.is_zone_animation();
        if !(supports_zones && (animated || self.effect == Effect::RgbZones)) {
            return LightingFrame::Global(self.output(seconds, button_flash));
        }
        if !self.enabled {
            return LightingFrame::Zones([[0; 3]; ZONE_COUNT]);
        }
        if animated {
            return LightingFrame::Zones(self.zone_animation(self.cycle(seconds)));
        }
        let levels = self
            .zone_brightness
            .unwrap_or([self.brightness; ZONE_COUNT]);
        LightingFrame::Zones(std::array::from_fn(|index| {
            let level = u16::from(levels[index].min(100));
            self.zone_colors[index].map(|channel| ((u16::from(channel) * level + 50) / 100) as u8)
        }))
    }

    fn cycle(&self, seconds: f64) -> f64 {
        let rate = self.effect.speed_index().map_or(0.0, |i| {
            let speed = f64::from(self.speeds[i].clamp(1, 100));
            if speed <= 50.0 {
                0.16 + (speed - 1.0) * (0.55 - 0.16) / 49.0
            } else {
                0.55 + (speed - 50.0) * (0.95 - 0.55) / 50.0
            }
        });
        seconds * rate
    }

    fn brightness(&self) -> f64 {
        f64::from(self.brightness.min(100)) / 100.0
    }

    fn zone_animation(&self, cycle: f64) -> ZoneColors {
        let brightness = self.brightness();
        match self.effect {
            Effect::RainbowWave => {
                let mut colors = [[0; 3]; ZONE_COUNT];
                for (step, zone) in PERIMETER.into_iter().enumerate() {
                    let phase = cycle - step as f64 / ZONE_COUNT as f64;
                    colors[zone] = scale(hsv_rgb(phase * 360.0, 1.0, 1.0), brightness);
                }
                colors
            }
            Effect::Matrix => ZONE_GRID.map(|(column, row)| {
                // Each column has its own cadence and phase. The head crosses the
                // button, then its green tail falls away and the column goes dark.
                let (rate, offset) = MATRIX_TRACKS[usize::from(column)];
                let head = (cycle * rate + offset).rem_euclid(1.0) * 6.2 - 0.55;
                let trail = head - f64::from(row);
                let arrival = smoothstep(((trail + 0.45) / 0.45).clamp(0.0, 1.0));
                let decay = (1.0 - trail.max(0.0) / 2.25).max(0.0).powi(2);
                let tip = (1.0 - trail.abs() / 0.7).max(0.0);
                scale(
                    blend(MATRIX_TAIL, MATRIX_HEAD, tip),
                    brightness * arrival * decay,
                )
            }),
            Effect::Ripple => {
                // Start between the two middle faders and expand toward the corners.
                let radius = cycle.rem_euclid(1.0) * 5.5 - 0.9;
                ZONE_GRID.map(|(column, row)| {
                    let x = (f64::from(column) - 2.5) * 0.8;
                    let y = f64::from(row) - 3.0;
                    // Grid coordinates are bounded; keep the AppImage's glibc 2.34 ABI.
                    let distance = (x * x + y * y).sqrt();
                    let pulse = (1.0 - (distance - radius).abs() / 0.9).max(0.0);
                    scale(self.color, brightness * (0.06 + 0.94 * smoothstep(pulse)))
                })
            }
            Effect::ColorMatrix => color_matrix_palette(cycle).map(|rgb| scale(rgb, brightness)),
            _ => unreachable!("Only per-zone animations have animated zone frames"),
        }
    }

    pub fn output(&self, seconds: f64, button_flash: Option<(char, Duration)>) -> Rgb {
        if !self.enabled {
            return [0; 3];
        }
        let cycle = self.cycle(seconds);
        let phase = cycle.rem_euclid(1.0);
        let wave = 0.5 + 0.5 * (phase * TAU).sin();
        let (color, level) = match self.effect {
            Effect::Static | Effect::RgbZones => (self.color, 1.0),
            Effect::Breathing => (self.color, 0.16 + 0.84 * wave),
            Effect::Rainbow | Effect::RainbowWave => (hsv_rgb(phase * 360.0, 1.0, 1.0), 1.0),
            Effect::Pulse | Effect::Ripple => (self.color, 0.12 + 0.88 * wave.powi(4)),
            Effect::Matrix => (MATRIX_TAIL, 0.15 + 0.85 * wave.powi(3)),
            Effect::ColorMatrix => (color_matrix_palette(cycle)[0], 1.0),
            Effect::ColorCycle => {
                let (h, s, v) = rgb_hsv(self.color);
                let palette = [
                    self.color,
                    hsv_rgb(h + 120.0, s.max(0.85), v.max(0.85)),
                    hsv_rgb(h + 240.0, s.max(0.85), v.max(0.85)),
                ];
                let pos = cycle.rem_euclid(3.0);
                let i = pos as usize;
                (
                    blend(palette[i], palette[(i + 1) % 3], smoothstep(pos.fract())),
                    1.0,
                )
            }
            Effect::TwoToneFade => (
                blend(
                    self.color,
                    self.secondary_color,
                    0.5 - 0.5 * (phase * TAU).cos(),
                ),
                1.0,
            ),
            Effect::TwoToneSwitch => (
                if phase < 0.5 {
                    self.color
                } else {
                    self.secondary_color
                },
                1.0,
            ),
            Effect::DoubleFlash => {
                let peak = |at: f64| (1.0 - ((phase - at) / 0.085).powi(2)).max(0.0);
                (self.color, 0.08 + 0.92 * peak(0.09).max(peak(0.32)))
            }
            Effect::Candle => {
                // Layer irregular flickers on top of a slower drift; keep the chosen hue.
                let wave = |frequency: f64| (cycle * TAU * frequency + 0.7).sin();
                (
                    self.color,
                    0.72 + 0.12 * wave(2.17) + 0.10 * wave(5.91) + 0.06 * wave(11.13),
                )
            }
            Effect::ButtonFlash => (self.feedback_color(button_flash), 1.0),
        };
        let brightness = self.brightness();
        color.map(|channel| (f64::from(channel) * brightness * level).round() as u8)
    }

    fn feedback_color(&self, flash: Option<(char, Duration)>) -> Rgb {
        let Some((button @ 'A'..='D', age)) = flash.filter(|(_, age)| *age < BUTTON_FLASH_DURATION)
        else {
            return self.color;
        };
        let pulse = self.button_colors[button as usize - 'A' as usize];
        let fade = age.saturating_sub(BUTTON_FLASH_HOLD).as_secs_f64()
            / (BUTTON_FLASH_DURATION - BUTTON_FLASH_HOLD).as_secs_f64();
        blend(pulse, self.color, smoothstep(fade))
    }
}

fn color_matrix_palette(cycle: f64) -> ZoneColors {
    let position = cycle * COLOR_MATRIX_STEPS_PER_CYCLE;
    let step = position as u64;
    let from = color_matrix_hues(step);
    let to = color_matrix_hues(step.wrapping_add(1));
    let fade = smoothstep(position.fract());
    std::array::from_fn(|zone| {
        let arc = (to[zone] - from[zone] + 180.0).rem_euclid(360.0) - 180.0;
        // Keep the value at full brightness. Interleaved saturation levels
        // distinguish two buttons even when their hues cross mid-transition.
        let slot = (zone * 5) % ZONE_COUNT;
        let saturation = 1.0 - 0.45 * slot as f64 / (ZONE_COUNT - 1) as f64;
        hsv_rgb(from[zone] + arc * fade, saturation, 1.0)
    })
}

fn color_matrix_hues(step: u64) -> [f64; ZONE_COUNT] {
    // Spread colors evenly around the wheel. Adjacent steps use different
    // rings of hues, so a button changes even if it draws the same slot again.
    let spacing = 360.0 / ZONE_COUNT as f64;
    let offset = (step % 3) as f64 * spacing / 3.0;
    let mut palette = std::array::from_fn(|i| offset + spacing * i as f64);
    // Fisher–Yates with SplitMix64. Seed by the step so neighboring
    // transitions agree on the palette they share.
    let mut state = step;
    for end in (1..ZONE_COUNT).rev() {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let bits = (state ^ (state >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        let index = ((bits ^ (bits >> 31)) % (end + 1) as u64) as usize;
        palette.swap(end, index);
    }
    palette
}

fn scale(rgb: Rgb, level: f64) -> Rgb {
    rgb.map(|channel| (f64::from(channel) * level).round() as u8)
}

fn smoothstep(x: f64) -> f64 {
    x * x * (3.0 - 2.0 * x)
}

fn blend(first: Rgb, second: Rgb, amount: f64) -> Rgb {
    std::array::from_fn(|i| {
        let a = f64::from(first[i]);
        (a + (f64::from(second[i]) - a) * amount).round() as u8
    })
}

fn hsv_rgb(hue: f64, saturation: f64, value: f64) -> Rgb {
    let hue = hue.rem_euclid(360.0) / 60.0;
    let c = value * saturation;
    let x = c * (1.0 - (hue % 2.0 - 1.0).abs());
    let m = value - c;
    let rgb = match hue as u8 {
        0 => [c, x, 0.0],
        1 => [x, c, 0.0],
        2 => [0.0, c, x],
        3 => [0.0, x, c],
        4 => [x, 0.0, c],
        _ => [c, 0.0, x],
    };
    rgb.map(|v| ((v + m) * 255.0).round() as u8)
}

fn rgb_hsv(rgb: Rgb) -> (f64, f64, f64) {
    let [r, g, b] = rgb.map(|v| f64::from(v) / 255.0);
    let (min, max) = (r.min(g).min(b), r.max(g).max(b));
    let delta = max - min;
    let hue = if delta == 0.0 {
        0.0
    } else if max == r {
        (g - b) / delta
    } else if max == g {
        (b - r) / delta + 2.0
    } else {
        (r - g) / delta + 4.0
    };
    (
        hue.rem_euclid(6.0) * 60.0,
        if max == 0.0 { 0.0 } else { delta / max },
        max,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_v1_settings_and_fills_only_new_speeds() {
        let lighting: Lighting = serde_json::from_str(
            r#"{"color":[70,80,90],"brightness":81,"effect":"pulse","speeds":[31,46,67,95],"enabled":false}"#,
        ).unwrap();
        assert_eq!(
            lighting.speeds,
            [31, 46, 67, 95, 50, 50, 50, 50, 50, 50, 50, 50]
        );
        assert_eq!(lighting.color, [70, 80, 90]);
        assert_eq!(lighting.effect, Effect::Pulse);
        assert!(!lighting.enabled);
        assert_eq!(lighting.button_colors, Lighting::default().button_colors);
        assert_eq!(lighting.zone_colors, [DEFAULT_COLOR; ZONE_COUNT]);
    }

    #[test]
    fn previous_speed_slots_are_kept_and_zone_presets_round_trip() {
        let older: Lighting =
            serde_json::from_str(r#"{"effect":"candle","speeds":[10,20,30,40,60,70,80,90]}"#)
                .unwrap();
        assert_eq!(
            older.speeds,
            [10, 20, 30, 40, 60, 70, 80, 90, 50, 50, 50, 50]
        );
        let mut lighting: Lighting = serde_json::from_str(
            r#"{"effect":"ripple","speeds":[10,20,30,40,60,70,80,90,42,74,39]}"#,
        )
        .unwrap();
        assert_eq!(
            lighting.speeds,
            [10, 20, 30, 40, 60, 70, 80, 90, 42, 74, 39, 50]
        );
        lighting.effect = Effect::ColorMatrix;
        lighting.speeds[11] = 81;
        let saved = serde_json::to_vec(&lighting).unwrap();
        assert_eq!(
            serde_json::from_slice::<Lighting>(&saved).unwrap(),
            lighting
        );
    }

    #[test]
    fn color_matrix_fades_between_shuffled_palettes_without_dimming_or_jumps() {
        let lighting = Lighting {
            effect: Effect::ColorMatrix,
            brightness: 60,
            ..Lighting::default()
        };
        let palette = |position: f64| {
            let seconds = position / (COLOR_MATRIX_STEPS_PER_CYCLE * 0.55);
            let LightingFrame::Zones(colors) = lighting.frame(true, seconds, None) else {
                panic!("Color Matrix must render per-zone colors");
            };
            colors
        };
        for step in 0..32 {
            let start = f64::from(step);
            let from = palette(start);
            let middle = palette(start + 0.5);
            let to = palette(start + 1.0);
            for frame in [
                from,
                palette(start + 0.25),
                middle,
                palette(start + 0.75),
                to,
            ] {
                assert!(frame.iter().all(|rgb| rgb.contains(&153)));
                assert!(frame
                    .iter()
                    .enumerate()
                    .all(|(i, rgb)| !frame[..i].contains(rgb)));
            }
            assert!((0..ZONE_COUNT).all(|i| from[i] != middle[i] && middle[i] != to[i]));
            let before = palette(start + 0.999);
            let after = palette(start + 1.001);
            assert!(before
                .iter()
                .flatten()
                .zip(after.iter().flatten())
                .all(|(a, b)| a.abs_diff(*b) <= 1));
        }
        // Three steps later the same set of hues is available, with a new permutation.
        let first = color_matrix_hues(0);
        let fourth = color_matrix_hues(3);
        assert!(first.iter().all(|hue| fourth.contains(hue)));
        assert_ne!(first, fourth);
    }

    #[test]
    fn rainbow_moves_one_button_clockwise_in_a_twelfth_of_a_cycle() {
        let lighting = Lighting {
            effect: Effect::RainbowWave,
            ..Lighting::default()
        };
        let LightingFrame::Zones(before) = lighting.frame(true, 0.0, None) else {
            panic!("Wave must render per-zone colors");
        };
        let LightingFrame::Zones(after) = lighting.frame(true, 1.0 / (12.0 * 0.55), None) else {
            panic!("Wave must render per-zone colors");
        };
        assert_eq!(before[11], [255, 0, 0]);
        assert!(before
            .iter()
            .enumerate()
            .all(|(i, c)| !before[..i].contains(c)));
        for (old, next) in PERIMETER
            .into_iter()
            .zip(PERIMETER.into_iter().cycle().skip(1))
        {
            assert_eq!(before[old], after[next]);
        }
    }

    #[test]
    fn matrix_falls_down_left_column_and_ripple_expands_to_both_corners() {
        let mut lighting = Lighting {
            effect: Effect::Matrix,
            color: [16, 80, 240],
            ..Lighting::default()
        };
        let at_top = lighting.zone_animation(0.0);
        let lower = lighting.zone_animation(0.24);
        assert!(at_top[11][1] > 180 && at_top[10][1] == 0);
        assert!(lower[10][1] > lower[11][1] && lower[11][1] > 0);
        assert!(lower.iter().all(|[r, g, b]| g >= r && g >= b));

        lighting.effect = Effect::Ripple;
        let center = lighting.zone_animation(0.24);
        let edges = lighting.zone_animation(0.82);
        assert_eq!(center[5], center[6]);
        assert!(center[5][2] > 230 && center[11][2] < 20);
        assert_eq!(edges[11], edges[2]);
        assert!(edges[11][2] > 230 && edges[5][2] < 20);
    }

    #[test]
    fn zone_animations_follow_speed_and_brightness_and_have_global_fallbacks() {
        for effect in [
            Effect::RainbowWave,
            Effect::Matrix,
            Effect::Ripple,
            Effect::ColorMatrix,
        ] {
            let mut lighting = Lighting {
                effect,
                ..Lighting::default()
            };
            let wave = lighting.frame(true, 0.6, None);
            lighting.speeds[effect.speed_index().unwrap()] = 90;
            let LightingFrame::Zones(bright) = lighting.frame(true, 0.6, None) else {
                panic!("Animation must render per-zone colors");
            };
            assert_ne!(wave, LightingFrame::Zones(bright));
            lighting.brightness = 40;
            let LightingFrame::Zones(dim) = lighting.frame(true, 0.6, None) else {
                panic!("Dimming must keep all zones");
            };
            assert!(bright.iter().flatten().any(|&channel| channel > 60));
            assert!(dim.iter().flatten().all(|&channel| channel <= 102));
            assert!(dim.iter().flatten().any(|&channel| channel > 20));
            assert!(matches!(
                lighting.frame(false, 0.6, None),
                LightingFrame::Global(_)
            ));
            lighting.enabled = false;
            assert_eq!(
                lighting.frame(true, 0.6, None),
                LightingFrame::Zones([[0; 3]; ZONE_COUNT])
            );
        }
    }

    #[test]
    fn zones_keep_their_positions_when_dimmed_and_fall_back_on_regular_rgb() {
        let mut lighting = Lighting {
            color: [40, 80, 120],
            brightness: 50,
            effect: Effect::RgbZones,
            zone_colors: [[0; 3]; ZONE_COUNT],
            ..Lighting::default()
        };
        lighting.zone_colors[0] = [0, 0, 253];
        lighting.zone_colors[2] = [161, 0, 0];
        lighting.zone_colors[9] = [0, 255, 77];

        let mut expected = [[0; 3]; ZONE_COUNT];
        expected[0] = [0, 0, 127];
        expected[2] = [81, 0, 0];
        expected[9] = [0, 128, 39];
        assert_eq!(
            lighting.frame(true, 0.0, None),
            LightingFrame::Zones(expected)
        );
        assert_eq!(
            lighting.frame(false, 0.0, None),
            LightingFrame::Global([20, 40, 60])
        );
        lighting.enabled = false;
        assert_eq!(
            lighting.frame(true, 1.0, None),
            LightingFrame::Zones([[0; 3]; ZONE_COUNT])
        );
        assert_eq!(lighting.zone_colors[9], [0, 255, 77]);
    }

    #[test]
    fn previous_palettes_keep_their_brightness_and_save_independent_levels() {
        let mut lighting: Lighting =
            serde_json::from_str(r#"{"effect":"rgb_zones","color":[40,80,120],"brightness":40}"#)
                .unwrap();
        let previous = lighting.frame(true, 0.0, None);
        lighting.normalize();
        assert_eq!(lighting.zone_brightness, Some([40; ZONE_COUNT]));
        assert_eq!(lighting.frame(true, 0.0, None), previous);

        let mut levels = [40; ZONE_COUNT];
        levels[0] = 0;
        levels[2] = 60;
        levels[9] = 150;
        lighting.zone_brightness = Some(levels);
        lighting.normalize();
        let saved = serde_json::to_vec(&lighting).unwrap();
        let reloaded: Lighting = serde_json::from_slice(&saved).unwrap();
        levels[9] = 100;
        assert_eq!(reloaded.zone_brightness, Some(levels));
        let mut expected = [[102, 48, 0]; ZONE_COUNT];
        expected[0] = [0; 3];
        expected[2] = [153, 72, 0];
        expected[9] = DEFAULT_COLOR;
        assert_eq!(
            reloaded.frame(true, 0.0, None),
            LightingFrame::Zones(expected)
        );
        assert_eq!(
            reloaded.frame(false, 0.0, None),
            LightingFrame::Global([16, 32, 48])
        );
    }

    #[test]
    fn custom_palette_has_a_continuous_fade_and_a_hard_switch() {
        let mut lighting = Lighting {
            color: [200, 0, 0],
            secondary_color: [0, 0, 160],
            effect: Effect::TwoToneFade,
            brightness: 50,
            ..Lighting::default()
        };
        assert_eq!(lighting.output(0.0, None), [100, 0, 0]);
        assert_eq!(lighting.output(0.25 / 0.55, None), [50, 0, 40]);
        assert_eq!(lighting.output(0.5 / 0.55, None), [0, 0, 80]);
        lighting.effect = Effect::TwoToneSwitch;
        assert_eq!(lighting.output(0.49 / 0.55, None), [100, 0, 0]);
        assert_eq!(lighting.output(0.51 / 0.55, None), [0, 0, 80]);
    }

    #[test]
    fn flashes_per_button_then_returns_to_background_and_respects_off() {
        let mut lighting = Lighting {
            color: [40, 80, 120],
            effect: Effect::ButtonFlash,
            brightness: 50,
            button_colors: [[100, 0, 0], [0, 100, 0], [0, 0, 100], [100, 100, 0]],
            ..Lighting::default()
        };
        assert_eq!(
            lighting.output(0.0, Some(('C', Duration::from_millis(0)))),
            [0, 0, 50]
        );
        assert_eq!(
            lighting.output(0.0, Some(('D', Duration::from_millis(50)))),
            [50, 50, 0]
        );
        assert_eq!(
            lighting.output(0.0, Some(('A', Duration::from_millis(295)))),
            [35, 20, 30]
        );
        assert_eq!(
            lighting.output(0.0, Some(('A', BUTTON_FLASH_DURATION))),
            [20, 40, 60]
        );
        lighting.enabled = false;
        assert_eq!(
            lighting.output(0.0, Some(('B', Duration::from_millis(20)))),
            [0; 3]
        );
    }

    #[test]
    fn double_flash_has_two_distinct_peaks_and_candle_keeps_user_color() {
        let mut lighting = Lighting {
            color: [200, 0, 0],
            effect: Effect::DoubleFlash,
            ..Lighting::default()
        };
        assert!(lighting.output(0.09 / 0.55, None)[0] > lighting.output(0.2 / 0.55, None)[0]);
        assert!(lighting.output(0.32 / 0.55, None)[0] > lighting.output(0.7 / 0.55, None)[0]);
        lighting.effect = Effect::Candle;
        let first = lighting.output(0.0, None);
        let second = lighting.output(0.24, None);
        assert_ne!(first, second);
        assert_eq!(first[1..], [0, 0]);
        assert_eq!(second[1..], [0, 0]);
    }
}
