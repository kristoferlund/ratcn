//! Small color helpers for deriving state colors from a theme's base palette.
//!
//! A theme stores only base colors. Where a state color is a uniform function
//! of a base color — a well separating from the background on focus, a fill
//! deepening, a control dimming when disabled — components derive it with these
//! helpers rather than the theme storing every variant. All operate on channels
//! resolved by [`resolve_rgb`]: `Color::Rgb` directly, and the 16 named colors
//! via a fixed VGA approximation, so a color derived from a named base is an
//! `Rgb` near it. `Indexed` and `Reset` carry no channels to resolve and pass
//! through unchanged.

use ratatui::style::Color;

// How far the library moves a color to express a state. Each is a contrast
// ratio between the color at rest and the color in that state, not a blend
// percentage: the same percentage is a clear change on one color and none at
// all on another, while the same ratio looks alike on a dark theme, a light one
// and one solved from the user's terminal. Centralised so the visual design
// language reads in one place; each names the kind of element it governs.

/// How far a control's fill (a button, a tab) moves on focus.
pub const FOCUS_STEP: f64 = 1.25;

/// How far a control's fill moves under the pointer, measured from rest. It is
/// as far past [`FOCUS_STEP`] as that is past rest, so moving the pointer over
/// an already-focused control is as visible as focusing it was.
pub const HOVER_STEP: f64 = 1.55;

/// How far an inset well (input, list) moves on focus: gentler than a button,
/// because a well is larger and carries muted text at every step.
pub const FIELD_FOCUS_STEP: f64 = 1.2;

/// The well counterpart to [`HOVER_STEP`], measured from rest.
pub const FIELD_HOVER_STEP: f64 = 1.4;

/// How far the cursor row sits from the resting well it is in. The largest
/// step, because it marks one row out of many, and it has to stay ahead of the
/// hovered well around it.
pub const ROW_FOCUS_STEP: f64 = 1.8;

/// How far a line that carries the state by itself, such as an outline button's
/// border, moves on focus at least. Larger than a fill's step, because a line is
/// a sliver of a cell.
pub const LINE_FOCUS_STEP: f64 = 2.0;

/// The line counterpart to [`HOVER_STEP`], measured from rest.
pub const LINE_HOVER_STEP: f64 = 3.0;

/// How far a disabled well blends from the field toward the surface behind it:
/// halfway, so it recedes from an enabled well and still shows on a dialog.
const DISABLED_DIM: u16 = 50;

/// How far a disabled loud fill blends toward the surface: far enough to be
/// quieter than the same control enabled, near enough that a destructive button
/// is still red.
const DISABLED_FILL_DIM: u16 = 70;

// The contrast each kind of thing keeps against what it is drawn on.

/// WCAG 2.1 normal text (1.4.3), what a label clears on every fill it can land
/// on.
pub const TEXT_FLOOR: f64 = 4.5;

/// WCAG 2.1 non-text contrast (1.4.11), what a border, a ring or a marker
/// clears against what it is drawn on.
pub const LINE_FLOOR: f64 = 3.0;

/// What the text of a disabled control keeps. WCAG exempts inactive controls,
/// but what one says is still worth reading: this is quieter than any enabled
/// text and not yet hard to make out.
pub const DISABLED_FLOOR: f64 = 3.0;

/// Resolve a color to rgb channels: `Rgb` as-is, the 16 named colors via a
/// fixed VGA approximation, `Indexed`/`Reset` to `None` (the terminal owns
/// their palette and offers no way to read it back).
///
/// The one channel table in the crate — state derivation here and backdrop
/// dimming both resolve through it, so they cannot disagree about which colors
/// are scalable.
#[must_use]
pub const fn resolve_rgb(color: Color) -> Option<(u8, u8, u8)> {
    match color {
        Color::Rgb(r, g, b) => Some((r, g, b)),
        Color::Black => Some((0, 0, 0)),
        Color::Red => Some((128, 0, 0)),
        Color::Green => Some((0, 128, 0)),
        Color::Yellow => Some((128, 128, 0)),
        Color::Blue => Some((0, 0, 128)),
        Color::Magenta => Some((128, 0, 128)),
        Color::Cyan => Some((0, 128, 128)),
        Color::Gray => Some((192, 192, 192)),
        Color::DarkGray => Some((128, 128, 128)),
        Color::LightRed => Some((255, 0, 0)),
        Color::LightGreen => Some((0, 255, 0)),
        Color::LightYellow => Some((255, 255, 0)),
        Color::LightBlue => Some((0, 0, 255)),
        Color::LightMagenta => Some((255, 0, 255)),
        Color::LightCyan => Some((0, 255, 255)),
        Color::White => Some((255, 255, 255)),
        Color::Indexed(_) | Color::Reset => None,
    }
}

/// Relative luminance of the channels [`resolve_rgb`] reads, per WCAG 2.1 —
/// `None` for a color that carries none.
///
/// This is the crate's one definition of how light a color is. The derivation
/// and the tests that hold it to contrast floors share it, so a theme cannot
/// pass a floor that is measured differently than it was solved.
#[must_use]
pub fn luminance(color: Color) -> Option<f64> {
    let (r, g, b) = resolve_rgb(color)?;
    Some(0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b))
}

/// The sRGB transfer function: one channel, linearised.
fn linear(channel: u8) -> f64 {
    let value = f64::from(channel) / 255.0;
    if value <= 0.039_28 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// The WCAG 2.1 contrast ratio between two colors, from 1.0 to 21.0 — `None`
/// if either carries no channels to measure.
#[must_use]
pub fn contrast(a: Color, b: Color) -> Option<f64> {
    match (luminance(a), luminance(b)) {
        (Some(a), Some(b)) => Some((a.max(b) + 0.05) / (a.min(b) + 0.05)),
        _ => None,
    }
}

/// Whether a color is light enough that things drawn against it have to get
/// darker to be seen. Unreadable colors are taken as dark, which is the
/// assumption the crate's own default makes.
#[must_use]
fn is_light(anchor: Color) -> bool {
    luminance(anchor).is_some_and(|luminance| luminance > 0.5)
}

/// The end of the gray ramp `anchor` sits furthest from: white for a dark
/// anchor, black for a light one.
///
/// This is the direction "more" points in. A well is lifted out of the
/// background by shifting it this way, and each rung above it goes further the
/// same way, so one call decides a whole ladder's polarity — on a dark terminal
/// the wells lighten, on a light one they darken, and nothing else in the
/// derivation has to know which.
///
/// A color with no channels to read is taken as dark, so a theme that leaves
/// its background to the terminal keeps the lighter-is-more direction the
/// crate's own default has.
#[must_use]
pub fn away_from(anchor: Color) -> Color {
    if is_light(anchor) {
        Color::Black
    } else {
        Color::White
    }
}

/// The end of the gray ramp `anchor` sits nearest to — the mirror of
/// [`away_from`], and the direction "quieter" points in.
///
/// A filled control deepens toward the screen's own end as it gains focus,
/// rather than climbing away from it like a well: the fill is already the loud
/// thing on the screen, and the state change is meant to read as pressed.
#[must_use]
pub fn nearest_to(anchor: Color) -> Color {
    if is_light(anchor) {
        Color::White
    } else {
        Color::Black
    }
}

/// The first of these two that [`resolve_rgb`] can read channels from.
///
/// A blend *target* has to be a real color. [`Color::Reset`] is a real color on
/// screen — it is the terminal's own — but nothing here can read it, and
/// blending toward it returns the original unchanged, which is how a state
/// silently stops being a state. Name the layer you mean and the layer to fall
/// back to when the theme leaves that one to the terminal.
#[must_use]
pub const fn blendable(color: Color, fallback: Color) -> Color {
    match resolve_rgb(color) {
        Some(_) => color,
        None => fallback,
    }
}

/// Blend `color` toward `toward` by `amount` percent, keeping a fraction of the
/// original hue so a dimmed control isn't flattened to a neutral grey (a
/// disabled destructive button stays red-ish). Amounts above 100 are treated
/// as 100.
///
/// If either color resolves to no rgb channels (see [`resolve_rgb`]), `color`
/// passes through unchanged.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    reason = "each channel is a weighted average of two u8s, so it stays within 0..=255 and the `as u8` cast cannot truncate"
)]
pub const fn dim(color: Color, toward: Color, amount: u16) -> Color {
    match (resolve_rgb(color), resolve_rgb(toward)) {
        (Some((r, g, b)), Some((tr, tg, tb))) => {
            let amount = if amount > 100 { 100 } else { amount };
            let keep = 100 - amount;
            // `+ 50` rounds to nearest rather than flooring.
            Color::Rgb(
                ((r as u16 * keep + tr as u16 * amount + 50) / 100) as u8,
                ((g as u16 * keep + tg as u16 * amount + 50) / 100) as u8,
                ((b as u16 * keep + tb as u16 * amount + 50) / 100) as u8,
            )
        }
        _ => color,
    }
}

/// The first blend of `fill` toward `toward` that is `ratio` away from it, or
/// `toward` itself when even that is nearer.
///
/// `toward` is one of the two ends [`away_from`] and [`nearest_to`] return. A
/// color without channels (see [`resolve_rgb`]) passes through unchanged.
#[must_use]
pub fn step(fill: Color, toward: Color, ratio: f64) -> Color {
    (1..100)
        .map(|amount| dim(fill, toward, amount))
        .find(|blend| contrast(fill, *blend).is_none_or(|moved| moved >= ratio))
        .unwrap_or_else(|| dim(fill, toward, 100))
}

/// `text` as it is when it clears `floor` on every one of `backdrops`, or else
/// the nearest blend that does.
///
/// It moves further to the side of the first backdrop it is already on, and
/// crosses to the other only when that side has no room left. A single backdrop
/// always has a side that clears [`TEXT_FLOOR`]; when several have none in
/// common, the blend that does best on its worst backdrop wins. Getting
/// lighter, text brightens within its own hue before it pales, so a dark red
/// stays a red. Backdrops without channels (see [`resolve_rgb`]) cannot be
/// measured and do not count, and a `text` without them passes through.
#[must_use]
pub fn readable(text: Color, backdrops: &[Color], floor: f64) -> Color {
    let first = backdrops.iter().find_map(|backdrop| luminance(*backdrop));
    let (Some(ink), Some(behind)) = (luminance(text), first) else {
        return text;
    };
    let worst = |blend: Color| {
        backdrops
            .iter()
            .filter_map(|backdrop| contrast(blend, *backdrop))
            .fold(f64::INFINITY, f64::min)
    };
    // An untouched color keeps its name, so the terminal paints its own.
    if worst(text) >= floor {
        return text;
    }
    // Channels, not names: a terminal paints its own black and white.
    let (black, white) = (Color::Rgb(0, 0, 0), Color::Rgb(255, 255, 255));
    let bright = brightest(text);
    let darker = [(text, black), (black, black)];
    let lighter = [(text, bright), (bright, white)];
    let paths = if ink < behind {
        [darker, lighter]
    } else {
        [lighter, darker]
    };
    let mut best = (0.0, text);
    for (from, to) in paths.into_iter().flatten() {
        for amount in 0..=100 {
            let blend = dim(from, to, amount);
            let ratio = worst(blend);
            if ratio >= floor {
                return blend;
            }
            if ratio > best.0 {
                best = (ratio, blend);
            }
        }
    }
    best.1
}

/// `color` with its channels scaled up until one is full: as bright as it gets
/// without losing its hue.
fn brightest(color: Color) -> Color {
    let Some((red, green, blue)) = resolve_rgb(color) else {
        return color;
    };
    let full = u16::from(red.max(green).max(blue));
    let scale = |channel: u8| {
        (u16::from(channel) * 255)
            .checked_div(full)
            .and_then(|scaled| u8::try_from(scaled).ok())
            .unwrap_or(channel)
    };
    Color::Rgb(scale(red), scale(green), scale(blue))
}

/// A control's label and fill while focused, then while hovered, for a control
/// that is `label` on `fill` at rest.
///
/// The fill moves `toward` one end by [`FOCUS_STEP`] and [`HOVER_STEP`]: a loud
/// fill [`nearest_to`] the screen, so it reads as pressed, and a quiet one
/// [`away_from`] it, so it reads as raised. A fill already so close to that end
/// that the steps would not show moves the other way. The label follows only as
/// far as [`TEXT_FLOOR`] asks.
///
/// Labels come back as channels. The fills are, so a label still painted in the
/// terminal's own black or white could match one of them.
#[must_use]
pub fn state_colors(label: Color, fill: Color, toward: Color) -> [(Color, Color); 2] {
    let toward = if contrast(fill, toward).is_some_and(|room| room < HOVER_STEP) {
        away_from(toward)
    } else {
        toward
    };
    [FOCUS_STEP, HOVER_STEP].map(|ratio| {
        let moved = step(fill, toward, ratio);
        if resolve_rgb(moved).is_none() {
            return (label, moved);
        }
        let label = blendable(label, away_from(moved));
        (dim(readable(label, &[moved], TEXT_FLOOR), label, 0), moved)
    })
}

/// The color of a line while focused, then while hovered, for a control whose
/// border carries its state because it has no fill to move.
///
/// `line` is the color at rest and `page` what it is drawn on. Both states are
/// `accent` in its own hue, as light or as dark as it takes to be
/// [`LINE_FOCUS_STEP`] and [`LINE_HOVER_STEP`] from `line`, further away from
/// `page`. An `accent` that stands further out than that keeps its place, as far
/// as it leaves hover room to be as much stronger again.
///
/// A line that is already near black or white has no room to move on, so it
/// moves back toward `page` instead, never closer than [`LINE_FLOOR`]. Where
/// neither way has room for the full steps, the two states share what there is.
///
/// Without channels to read (see [`resolve_rgb`]) in `line` or `accent`, focus
/// is `accent` as it is, and hover a step or the whole way from it.
#[must_use]
pub fn line_states(line: Color, accent: Color, page: Color) -> [Color; 2] {
    let (black, white) = (Color::Rgb(0, 0, 0), Color::Rgb(255, 255, 255));
    let end = |light: bool| if light { white } else { black };
    let between = LINE_HOVER_STEP / LINE_FOCUS_STEP;
    let page = blendable(page, nearest_to(page));
    let (Some(rest), Some(behind), Some(reach)) =
        (luminance(line), luminance(page), luminance(accent))
    else {
        let away = end(!is_light(page));
        let moved = step(accent, away, between);
        let hovered = match contrast(accent, moved) {
            Some(ratio) if ratio >= between => moved,
            Some(_) => step(accent, nearest_to(page), between),
            None => away,
        };
        return [accent, hovered];
    };
    let ratio = |a: f64, b: f64| (a.max(b) + 0.05) / (a.min(b) + 0.05);

    let stands = ratio(rest, behind);
    let outward = if stands >= LINE_FLOOR {
        rest > behind
    } else {
        !is_light(page)
    };
    let from_page = ratio(rest, if outward { 1.0 } else { 0.0 });
    // A blend step can overshoot by a few channels, so stop short of the floor.
    let toward_page = stands / (LINE_FLOOR * 1.05);
    let (lighter, room) = if from_page < LINE_HOVER_STEP && toward_page > from_page {
        (!outward, toward_page)
    } else {
        (outward, from_page)
    };

    // How far a color is past the line, in the direction it moves.
    let past = |light: f64| {
        let moved = ratio(light, rest);
        if (light > rest) == lighter {
            moved
        } else {
            moved.recip()
        }
    };
    let between = between.min(room.sqrt());
    let furthest = room / between;
    let focused = past(reach).clamp(LINE_FOCUS_STEP.min(furthest), furthest);
    [focused, focused * between].map(|target| {
        // An untouched color keeps its name, so the terminal paints its own.
        if (past(reach) - target).abs() < f64::EPSILON {
            return accent;
        }
        let vivid = if lighter { brightest(accent) } else { accent };
        [
            (end(!lighter), accent),
            (accent, vivid),
            (vivid, end(lighter)),
        ]
        .into_iter()
        .flat_map(|(from, to)| (0..=100).map(move |amount| dim(from, to, amount)))
        .find(|blend| luminance(*blend).is_some_and(|light| past(light) >= target))
        .unwrap_or_else(|| end(lighter))
    })
}

/// The text and the fill of every disabled well, and of the controls beside it
/// that have no fill of their own.
///
/// `muted` and `field` are the theme's; `surface` is the furthest-forward layer
/// the control can sit on, or the background when the terminal owns that. When
/// it owns both, they are taken as black, as [`away_from`] does. The fill lands
/// between the two, so it recedes from an enabled well without disappearing into
/// a dialog, and the text recedes from muted text as far as [`DISABLED_FLOOR`]
/// lets it.
#[must_use]
pub fn disabled_well(muted: Color, field: Color, surface: Color) -> (Color, Color) {
    let surface = blendable(surface, nearest_to(surface));
    let fill = dim(field, surface, DISABLED_DIM);
    let text = dim(muted, surface, DISABLED_DIM);
    (readable(text, &[fill, surface], DISABLED_FLOOR), fill)
}

/// The label and the fill of a disabled control that is loud when enabled, such
/// as a default button. It keeps some of its hue, so a disabled destructive
/// button still reads as destructive.
#[must_use]
pub fn disabled_fill(muted: Color, fill: Color, surface: Color) -> (Color, Color) {
    let surface = blendable(surface, nearest_to(surface));
    let fill = dim(fill, surface, DISABLED_FILL_DIM);
    (readable(muted, &[fill], DISABLED_FLOOR), fill)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentages_above_one_hundred_clamp_to_the_endpoint() {
        let color = Color::Rgb(20, 40, 60);
        let toward = Color::Rgb(100, 120, 140);

        assert_eq!(dim(color, Color::Black, 101), Color::Rgb(0, 0, 0));
        assert_eq!(
            dim(color, Color::White, u16::MAX),
            Color::Rgb(255, 255, 255)
        );
        assert_eq!(dim(color, toward, 101), toward);
    }

    const BLACK: Color = Color::Rgb(0, 0, 0);
    const WHITE: Color = Color::Rgb(255, 255, 255);
    const DARK: Color = Color::Rgb(10, 10, 10);

    fn ratio(a: Color, b: Color) -> f64 {
        contrast(a, b).expect("both have channels")
    }

    #[test]
    fn a_line_takes_the_accents_hue_two_and_three_steps_from_rest() {
        let line = Color::Rgb(100, 100, 100);
        for (page, accent) in [
            (DARK, Color::Rgb(38, 90, 210)),
            (WHITE, Color::Rgb(120, 160, 240)),
        ] {
            let [focused, hovered] = line_states(line, accent, page);
            assert!(ratio(focused, line) >= 2.0, "{focused:?}");
            assert!(ratio(hovered, line) >= 3.0, "{hovered:?}");
            assert!(ratio(hovered, page) > ratio(focused, page));
            assert!(ratio(focused, page) > ratio(line, page));
            for state in [focused, hovered] {
                let (red, _, blue) = resolve_rgb(state).expect("channels");
                assert!(blue > red, "{state:?} is not blue");
            }
        }
    }

    #[test]
    fn a_strong_accent_is_the_focused_line_as_it_is() {
        let line = Color::Rgb(100, 100, 100);
        let accent = Color::Rgb(140, 190, 250);
        assert!(ratio(accent, line) > 2.5, "further out than the least step");
        let [focused, hovered] = line_states(line, accent, DARK);
        assert_eq!(focused, accent);
        assert!(ratio(hovered, focused) >= 1.5);
    }

    /// White on dark and black on light cannot get any stronger.
    #[test]
    fn a_line_with_no_room_moves_back_and_stays_visible() {
        for (line, page) in [
            (Color::White, DARK),
            (WHITE, DARK),
            (Color::Rgb(254, 254, 254), DARK),
            (Color::Black, Color::Rgb(250, 250, 250)),
            // A gray that counts as dark by its luminance.
            (Color::Black, Color::Rgb(180, 180, 180)),
        ] {
            for accent in [Color::LightCyan, Color::Rgb(170, 0, 0), line] {
                let [focused, hovered] = line_states(line, accent, page);
                let states = format!("{line:?} on {page:?}: {focused:?}, {hovered:?}");
                assert!(ratio(focused, line) >= 2.0, "{states}");
                assert!(ratio(hovered, line) >= 3.0, "{states}");
                assert!(ratio(focused, page) >= 3.0, "{states}");
                assert!(ratio(hovered, page) >= 3.0, "{states}");
            }
        }
    }

    #[test]
    fn a_line_without_channels_still_shows_both_states() {
        let gray = Color::Rgb(100, 100, 100);
        for (line, accent, page) in [
            (gray, Color::Indexed(33), DARK),
            (gray, Color::Indexed(33), WHITE),
            (Color::Reset, Color::White, Color::Reset),
            (Color::Reset, Color::LightBlue, Color::Reset),
            (Color::Reset, Color::Black, WHITE),
        ] {
            let [focused, hovered] = line_states(line, accent, page);
            assert_eq!(focused, accent);
            assert_ne!(hovered, focused);
            assert!(contrast(hovered, focused).is_none_or(|apart| apart >= 1.5));
        }
    }

    #[test]
    fn a_disabled_control_recedes_when_the_terminal_owns_every_layer() {
        let field = Color::Rgb(31, 31, 31);
        let (_, well) = disabled_well(Color::Gray, field, Color::Reset);
        let (_, fill) = disabled_fill(Color::Gray, Color::LightRed, Color::Reset);
        assert!(ratio(well, BLACK) < ratio(field, BLACK));
        assert!(ratio(fill, BLACK) < ratio(Color::LightRed, BLACK));
    }

    #[test]
    fn named_colors_derive_visible_state_changes() {
        // A named color resolves to its VGA approximation and scales like the
        // equivalent `Rgb`, so focus/hover/disabled stay visible on
        // named-color themes.
        assert_eq!(
            dim(Color::LightBlue, Color::Black, 10),
            dim(Color::Rgb(0, 0, 255), Color::Black, 10)
        );
        assert_ne!(dim(Color::LightBlue, Color::Black, 10), Color::LightBlue);
        assert_eq!(
            dim(Color::Red, Color::Black, 50),
            dim(Color::Rgb(128, 0, 0), Color::Rgb(0, 0, 0), 50)
        );
    }

    /// A blend toward either endpoint rounds to nearest. The boundaries are
    /// where a rounding difference would show.
    #[test]
    fn dimming_rounds_to_nearest_at_both_endpoints() {
        let gray = Color::Rgb(128, 128, 128);

        assert_eq!(dim(gray, Color::Black, 0), gray, "nothing moves at all");
        assert_eq!(dim(gray, Color::White, 0), gray);
        assert_eq!(
            dim(gray, Color::Black, 100),
            Color::Rgb(0, 0, 0),
            "all the way down"
        );
        assert_eq!(
            dim(gray, Color::White, 100),
            Color::Rgb(255, 255, 255),
            "all the way up"
        );
        // Halves round away from zero, in both directions and at both ends.
        assert_eq!(
            dim(Color::Rgb(1, 1, 1), Color::Black, 50),
            Color::Rgb(1, 1, 1)
        );
        assert_eq!(
            dim(Color::Rgb(3, 3, 3), Color::Black, 50),
            Color::Rgb(2, 2, 2)
        );
        assert_eq!(
            dim(Color::Rgb(254, 254, 254), Color::White, 50),
            Color::Rgb(255, 255, 255)
        );
        assert_eq!(
            dim(Color::Rgb(255, 255, 255), Color::Black, 1),
            Color::Rgb(252, 252, 252)
        );
    }

    /// A color the crate cannot read is taken as dark, so a theme that leaves
    /// its background to the terminal keeps the lighter-is-more direction the
    /// crate's own default has.
    #[test]
    fn an_unreadable_anchor_points_the_way_a_dark_one_does() {
        assert_eq!(
            away_from(Color::Reset),
            Color::White,
            "Color::Reset stopped pointing away toward white, so a terminal-background theme \
             lifts its wells the wrong way"
        );
        assert_eq!(
            nearest_to(Color::Reset),
            Color::Black,
            "Color::Reset stopped pointing nearest toward black, so a terminal-background \
             theme presses its fills the wrong way"
        );
    }

    /// The whole point of a step: the same change on a fill of any lightness,
    /// where one percentage would be 1.05:1 on a red and 1.4:1 on a near-black.
    #[test]
    fn a_step_is_the_same_contrast_on_any_fill() {
        for fill in [
            Color::Rgb(26, 26, 26),
            Color::Rgb(210, 15, 57),
            Color::Rgb(137, 180, 250),
            Color::Rgb(229, 229, 229),
        ] {
            for toward in [Color::Black, Color::White] {
                if contrast(fill, toward).expect("both have channels") < HOVER_STEP {
                    continue;
                }
                for ratio in [FOCUS_STEP, HOVER_STEP] {
                    let moved = contrast(fill, step(fill, toward, ratio)).expect("channels");
                    assert!(
                        (ratio..ratio + 0.1).contains(&moved),
                        "{fill:?} toward {toward:?} moved {moved:.3}:1, not {ratio}:1"
                    );
                }
            }
        }
    }

    /// A white button on a dark screen cannot brighten and a black one cannot
    /// darken, so a state that asked for it would be the resting color again.
    #[test]
    fn a_fill_at_the_end_it_moves_toward_moves_the_other_way() {
        for (fill, toward) in [
            (Color::White, Color::White),
            (Color::Rgb(240, 240, 240), Color::White),
            (Color::Black, Color::Black),
        ] {
            let [(_, focused), (_, hovered)] = state_colors(Color::Red, fill, toward);
            for (moved, ratio) in [(focused, FOCUS_STEP), (hovered, HOVER_STEP)] {
                let moved = contrast(fill, moved).expect("both have channels");
                assert!(moved >= ratio, "{fill:?} moved {moved:.2}:1, not {ratio}:1");
            }
        }
    }

    #[test]
    fn readable_moves_text_no_further_than_it_has_to() {
        let backdrop = Color::Rgb(30, 30, 46);
        let clears = Color::LightCyan;
        assert_eq!(
            readable(clears, &[backdrop], TEXT_FLOOR),
            clears,
            "text that already reads keeps its color, name included"
        );

        let faint = Color::Rgb(90, 90, 110);
        let moved = readable(faint, &[backdrop], TEXT_FLOOR);
        let ratio = contrast(moved, backdrop).expect("both have channels");
        assert!((TEXT_FLOOR..TEXT_FLOOR + 0.2).contains(&ratio), "{ratio}");
        assert!(
            luminance(moved) > luminance(faint),
            "light text on a dark backdrop gets lighter"
        );
    }

    /// Error text says error by being red. Blended straight toward white, Nord's
    /// muted red reads on a hovered field only once it is all but white.
    #[test]
    fn readable_keeps_a_dark_red_red() {
        let field = Color::Rgb(83, 89, 103);
        let Color::Rgb(red, green, blue) = readable(Color::Rgb(191, 97, 106), &[field], TEXT_FLOOR)
        else {
            panic!("expected channels");
        };
        assert_eq!(red, 255);
        assert!(green < 200 && blue < 200, "{red},{green},{blue}");
    }

    /// Light text on a mid-tone has nowhere further to go, and black reads.
    #[test]
    fn readable_crosses_the_backdrop_when_its_own_side_runs_out() {
        let backdrop = Color::Rgb(230, 90, 90);
        let pale = Color::Rgb(250, 240, 240);
        let moved = readable(pale, &[backdrop], TEXT_FLOOR);
        assert!(luminance(moved) < luminance(backdrop), "{moved:?}");
        assert!(contrast(moved, backdrop).is_some_and(|ratio| ratio >= TEXT_FLOOR));
    }

    /// No backdrop is out of reach, or a label could be left unreadable.
    #[test]
    fn every_gray_has_a_side_that_reads() {
        for gray in 0..=255 {
            let backdrop = Color::Rgb(gray, gray, gray);
            let text = readable(backdrop, &[backdrop], TEXT_FLOOR);
            let ratio = contrast(text, backdrop).expect("both have channels");
            assert!(ratio >= TEXT_FLOOR, "{ratio:.2}:1 on {backdrop:?}");
        }
    }

    /// A label the terminal owns cannot be measured, and the moved fill under it
    /// can, so the label is replaced by one that is sure to show.
    #[test]
    fn a_label_without_channels_gets_some_on_a_fill_that_has_them() {
        let fill = Color::Rgb(38, 38, 38);
        for (label, moved) in state_colors(Color::Reset, fill, Color::White) {
            assert!(contrast(label, moved).is_some_and(|ratio| ratio >= TEXT_FLOOR));
        }
        assert_eq!(
            state_colors(Color::Black, Color::Reset, Color::White),
            [(Color::Black, Color::Reset); 2],
            "with no fill to measure, nothing moves"
        );
    }

    /// Text that is clear of the darkest fill can still be lost on the lightest.
    #[test]
    fn readable_clears_every_backdrop_it_is_given() {
        let wells = [Color::Rgb(231, 38, 244), Color::Rgb(247, 60, 255)];
        let text = readable(Color::Rgb(255, 100, 103), &wells, LINE_FLOOR);
        for well in wells {
            assert!(contrast(text, well).is_some_and(|ratio| ratio >= LINE_FLOOR));
        }
        assert_eq!(
            readable(
                Color::Red,
                &[Color::Reset, Color::Rgb(255, 255, 255)],
                LINE_FLOOR
            ),
            Color::Red,
            "a backdrop the terminal owns does not count"
        );
    }

    #[test]
    fn unresolvable_colors_pass_through() {
        assert_eq!(dim(Color::Reset, Color::Black, 10), Color::Reset);
        assert_eq!(
            dim(Color::Indexed(42), Color::White, 10),
            Color::Indexed(42)
        );
        assert_eq!(
            dim(Color::Rgb(1, 2, 3), Color::Reset, 50),
            Color::Rgb(1, 2, 3)
        );
    }
}
