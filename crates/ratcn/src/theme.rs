//! The base palette every component derives its colors from, and the one place
//! a declared style override is resolved against it.
//!
//! A [`Theme`] stores base colors only. Each component owns a style struct whose
//! `from_theme` derives every slot it paints from those bases (with the shifts in
//! [`color`](crate::color)), and a `style(...)` builder that replaces the whole
//! derivation with a closure. [`resolve_style`] is the fork between the two,
//! shared so a theme switch cannot reach some components and miss others.

use ratatui::style::Color;

use crate::color::{
    DISABLED_FLOOR, FIELD_FOCUS_STEP, FIELD_HOVER_STEP, FOCUS_STEP, LINE_FLOOR, ROW_FOCUS_STEP,
    TEXT_FLOOR, away_from, blendable, contrast, dim, disabled_well, nearest_to, resolve_rgb, step,
};
use ratatui::symbols::border;

/// The style a component paints with: the override it was declared with, or the
/// colors derived from the active theme.
///
/// `custom` is the closure a component's `style(...)` builder stored. It is run
/// against the theme the frame is being painted with, never once at declaration —
/// which is what makes a style built from its argument follow a theme switch; a
/// fixed style ignores the argument. With nothing declared, `from_theme` — the
/// component's own derivation — answers instead.
///
/// Every built-in resolves in `paint`, where the colors are actually needed, bar
/// [`Select`](crate::Select), which also resolves in `declare` because the
/// style is a prop of the panel it declares there.
#[must_use]
pub fn resolve_style<S>(
    custom: Option<&dyn Fn(&Theme) -> S>,
    theme: &Theme,
    from_theme: impl FnOnce(&Theme) -> S,
) -> S {
    match custom {
        Some(custom) => custom(theme),
        None => from_theme(theme),
    }
}

/// A border line style for component-local styling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum BorderStyle {
    /// Plain single lines: `┌─┐`.
    Single,
    /// Single lines with rounded corners: `╭─╮`.
    Rounded,
    /// Double lines: `╔═╗`.
    Double,
    /// Thick lines: `┏━┓`.
    Heavy,
}

impl BorderStyle {
    /// The matching ratatui border set, for drawing with a `Block`.
    #[must_use]
    pub const fn to_border_set(self) -> border::Set<'static> {
        match self {
            Self::Single => border::PLAIN,
            Self::Rounded => border::ROUNDED,
            Self::Double => border::DOUBLE,
            Self::Heavy => border::THICK,
        }
    }
}

/// Backing storage for [`Theme::presets`].
const PRESETS: [Theme; 7] = [
    Theme::default_dark(),
    Theme::terminal(),
    Theme::catppuccin(),
    Theme::gruvbox(),
    Theme::nord(),
    Theme::tokyo_night(),
    Theme::solarized(),
];

/// Preset focus rings are derived, not stored: the preset's `primary` dimmed
/// this much toward its `background`.
///
/// The softening is small because a ring is a boundary — it has to clear 3:1
/// against both the background it is drawn on and the surface it frames, and
/// dimming toward the background is the ring spending exactly the contrast it
/// exists to have. A mid-luminance accent (Solarized's blue) runs out first.
const RING_DIM: u16 = 10;

/// A theme is a small color palette. Every field names a *purpose*, not a
/// component: the same `primary` paints a default button, a selected list row,
/// and a bar; the same `field` paints any inset "well" (lists, panels, bars).
///
/// Focus and disabled variants are derived by the components that need them,
/// not stored here (see [`crate::color`]): a focused fill moves until it has a
/// fixed contrast against itself at rest, so the change is as visible in one
/// theme as in another, in a direction read off `background` rather than
/// written into the component — a well climbs away from the screen, a filled
/// control deepens toward it, and on a light theme both of those are the other
/// way round in absolute terms. A disabled control dims toward the `surface`.
///
/// # The well ladder
///
/// `field` is the bottom rung of a four-level ladder every well is painted
/// from, and it sits *close* to `background` — one tone off it, not a slab
/// that competes with the screen. A component lifts from there: focused is one
/// step further from the background than at rest, focused-and-hovered further
/// still, and the cursor row inside a list is the furthest. The lift amounts
/// live in [`crate::color`]
/// ([`crate::color::FIELD_FOCUS_STEP`],
/// [`crate::color::FIELD_HOVER_STEP`], [`crate::color::ROW_FOCUS_STEP`]), and
/// the direction comes from [`crate::color::away_from`], so a palette that gets
/// `background` and `field` right gets the whole ladder right on either
/// polarity.
///
/// Text has to stay readable on every rung, which is what caps how far `field`
/// may sit from `background`: each rung spends contrast the palette can only
/// spend once. The built-in presets hold their `field` between 1.10:1 and
/// 1.35:1 of `background`, and every preset is checked against that window and
/// against WCAG text-contrast floors by the crate's own tests.
///
/// `surface` — dialogs and toasts — sits *between* the two: raised off the
/// background enough to read as a layer, still under the well, so a list
/// declared inside a dialog keeps the same "lifted out of what it sits on"
/// relationship it has on the screen. The whole order, back to front, is
/// `background` < `surface` < `field` < the rungs above it.
///
/// `accent` is the palette's vivid signature color (Catppuccin mauve, Gruvbox
/// orange, Solarized magenta, …), kept for the occasional creative splash — a
/// notification, a highlighted border — distinct from `primary`, the workhorse
/// accent components reach for by default.
///
/// # Authoring a palette
///
/// The type is `#[non_exhaustive]`, so a role can be added without breaking
/// every app that names a palette. That rules out a struct literal; start from
/// a preset and assign the fields you want instead. The fields stay public and
/// the presets are `const`, so this still works in a `const` context:
///
/// ```
/// use ratatui::style::Color;
/// use ratcn::Theme;
///
/// const fn operations() -> Theme {
///     let mut theme = Theme::default_dark();
///     theme.name = "Operations";
///     theme.accent = Color::LightCyan;
///     theme
/// }
///
/// const THEME: Theme = operations();
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Theme {
    /// Display name, for a theme picker.
    pub name: &'static str,

    // Text
    /// Ordinary text.
    pub foreground: Color,
    /// De-emphasized text: placeholders, descriptions, disabled labels.
    pub muted_foreground: Color,

    // Surfaces, back to front
    /// The furthest-back surface, behind everything else.
    pub background: Color,
    /// Raised surfaces that sit above the background — dialogs and toasts.
    pub surface: Color,
    /// Control surfaces — lists, select panels, and chart backdrops.
    pub field: Color,

    // Accents
    /// The workhorse accent: default buttons, selected rows, bars.
    pub primary: Color,
    /// Text drawn on top of `primary`, so it must contrast with it.
    pub primary_foreground: Color,
    /// The quieter accent, for secondary buttons and unselected tabs.
    pub secondary: Color,
    /// Text drawn on top of `secondary`.
    pub secondary_foreground: Color,
    /// The palette's vivid signature color, held back for occasional emphasis
    /// rather than used as a second `primary`.
    pub accent: Color,
    /// Destructive actions and error states.
    pub destructive: Color,
    /// Text drawn on top of `destructive`.
    pub destructive_foreground: Color,
    /// Warnings — less severe than `destructive`.
    pub warning: Color,

    // Lines and caret
    /// Borders and separators at rest.
    pub border: Color,
    /// The focus accent around a container — a focused pane's border, the
    /// modal dialog's frame. The shadcn `ring` role. Presets derive it from
    /// `primary`, dimmed 10% toward `background`.
    pub ring: Color,
    /// A text caret. No component ships with one today; the role is kept so
    /// text-entry components can be themed consistently when they land.
    pub cursor: Color,
}

impl Default for Theme {
    fn default() -> Self {
        Self::default_dark()
    }
}

impl Theme {
    /// A dark default theme inspired by shadcn/ui's default OKLCH palette,
    /// translated to opaque sRGB terminal colors.
    #[must_use]
    pub const fn default_dark() -> Self {
        let primary = Color::Rgb(229, 229, 229);
        let background = Color::Rgb(10, 10, 10);
        Self {
            name: "Default",
            foreground: Color::Rgb(250, 250, 250),
            muted_foreground: Color::Rgb(161, 161, 161),
            background,
            surface: Color::Rgb(18, 18, 18),
            field: Color::Rgb(31, 31, 31),
            primary,
            primary_foreground: Color::Rgb(23, 23, 23),
            secondary: Color::Rgb(38, 38, 38),
            secondary_foreground: Color::Rgb(250, 250, 250),
            accent: Color::Rgb(139, 92, 246),
            destructive: Color::Rgb(255, 100, 103),
            // The same tone `primary_foreground` uses, and for the same reason:
            // both are labels on a bright fill, where only a dark label holds
            // the floor across all three fill states.
            destructive_foreground: Color::Rgb(23, 23, 23),
            warning: Color::Rgb(250, 204, 21),
            border: Color::Rgb(97, 97, 97),
            ring: dim(primary, background, RING_DIM),
            cursor: Color::Rgb(140, 140, 140),
        }
    }

    /// The terminal's own palette: [`Color::Reset`] for the outer background
    /// and body text, named colors for the rest, whose derived states resolve
    /// through [`resolve_rgb`]'s fixed VGA approximation.
    ///
    /// `primary` is a neutral rather than a hue, because that approximation
    /// replaces a named accent with a fixed rgb the moment a state derives from
    /// it, and a neutral degrades into a neutral.
    ///
    /// The well surfaces are concrete dark rgb rather than [`Color::Reset`],
    /// which carries no channels for a focus, hover, or cursor-row fill to
    /// lighten from — so a light terminal gets dark wells under its own dark
    /// text. An app that has to work there wants [`Theme::adaptive`].
    #[must_use]
    pub const fn terminal() -> Self {
        let primary = Color::White;
        let background = Color::Reset;
        Self {
            name: "Terminal",
            foreground: Color::Reset,
            muted_foreground: Color::Gray,
            background,
            surface: Color::Rgb(18, 18, 18),
            field: Color::Rgb(31, 31, 31),
            primary,
            primary_foreground: Color::Black,
            secondary: Color::Rgb(38, 38, 38),
            // Fixed, as the fill under it is: the terminal's own text could be
            // dark.
            secondary_foreground: Color::Rgb(250, 250, 250),
            accent: Color::LightMagenta,
            destructive: Color::LightRed,
            destructive_foreground: Color::Black,
            warning: Color::Yellow,
            border: Color::DarkGray,
            ring: dim(primary, background, RING_DIM),
            cursor: Color::LightBlue,
        }
    }

    /// The Catppuccin Mocha palette: soft pastels on a deep indigo background,
    /// from `catppuccin/palette`'s `palette.json`.
    ///
    /// `surface` is off-palette, 30% of the way from `crust` to `base`; the
    /// flavor's own middle tone, `mantle`, leaves too little between a dialog
    /// and a well drawn inside it.
    #[must_use]
    pub const fn catppuccin() -> Self {
        let primary = Color::Rgb(137, 180, 250); // blue #89b4fa
        let background = Color::Rgb(17, 17, 27); // crust #11111b
        let field = Color::Rgb(30, 30, 46); // base #1e1e2e
        Self {
            name: "Catppuccin",
            foreground: Color::Rgb(205, 214, 244), // text #cdd6f4
            muted_foreground: Color::Rgb(166, 173, 200), // subtext0 #a6adc8
            background,
            surface: dim(background, field, 30),
            field,
            primary,
            primary_foreground: Color::Rgb(17, 17, 27), // crust #11111b
            secondary: Color::Rgb(49, 50, 68),          // surface0 #313244
            secondary_foreground: Color::Rgb(205, 214, 244), // text #cdd6f4
            accent: Color::Rgb(203, 166, 247),          // mauve #cba6f7
            destructive: Color::Rgb(243, 139, 168),     // red #f38ba8
            destructive_foreground: Color::Rgb(17, 17, 27), // crust #11111b
            warning: Color::Rgb(250, 179, 135),         // peach #fab387
            border: Color::Rgb(108, 112, 134),          // overlay0 #6c7086
            ring: dim(primary, background, RING_DIM),
            cursor: Color::Rgb(137, 180, 250), // blue #89b4fa
        }
    }

    /// The Gruvbox dark palette: warm, low-contrast retro tones, from
    /// `morhetz/gruvbox`'s `colors/gruvbox.vim`, using the *bright* accent
    /// variants dark mode calls for.
    ///
    /// `muted_foreground` is `light2` rather than the dimmer `light4`, which
    /// does not read on the upper rungs of the well ladder.
    ///
    /// `destructive_foreground` is `dark0_hard`, the palette's darkest tone:
    /// `dark0` does not read on the mid-luminance `bright_red`. `border` is
    /// `gray` rather than `dark4`, which is too faint on a dialog.
    #[must_use]
    pub const fn gruvbox() -> Self {
        let primary = Color::Rgb(250, 189, 47); // bright yellow #fabd2f
        let background = Color::Rgb(40, 40, 40); // dark0 #282828
        Self {
            name: "Gruvbox",
            foreground: Color::Rgb(235, 219, 178), // light1 #ebdbb2
            muted_foreground: Color::Rgb(213, 196, 161), // light2 #d5c4a1
            background,
            surface: Color::Rgb(50, 48, 47), // dark0_soft #32302f
            field: Color::Rgb(60, 56, 54),   // dark1 #3c3836
            primary,
            primary_foreground: Color::Rgb(40, 40, 40), // dark0 #282828
            secondary: Color::Rgb(80, 73, 69),          // dark2 #504945
            secondary_foreground: Color::Rgb(235, 219, 178), // light1 #ebdbb2
            accent: Color::Rgb(254, 128, 25),           // bright orange #fe8019
            destructive: Color::Rgb(251, 73, 52),       // bright red #fb4934
            destructive_foreground: Color::Rgb(29, 32, 33), // dark0_hard #1d2021
            warning: Color::Rgb(250, 189, 47),          // bright yellow #fabd2f
            border: Color::Rgb(146, 131, 116),          // gray #928374
            ring: dim(primary, background, RING_DIM),
            cursor: Color::Rgb(250, 189, 47), // bright yellow #fabd2f
        }
    }

    /// The Nord palette: cool desaturated blues, from `nordtheme/nord`'s
    /// `src/nord.css`.
    ///
    /// Text is `nord6`/`nord4`, both from Snow Storm, because Nord ships no dim
    /// neutral between its two ramps.
    ///
    /// `surface` is off-palette, the midpoint of `nord0` and `nord1`, which
    /// Nord has no tone between.
    ///
    /// `border` is off-palette: no Nord tone lands in the window a boundary
    /// needs on `nord0`.
    ///
    /// `destructive_foreground` is `nord0` deepened: `nord11`, the one red Nord
    /// ships, is so close to the middle of the ramp that neither end of the
    /// palette reads on it.
    #[must_use]
    pub const fn nord() -> Self {
        let primary = Color::Rgb(136, 192, 208); // nord8 #88c0d0
        let background = Color::Rgb(46, 52, 64); // nord0 #2e3440
        let field = Color::Rgb(59, 66, 82); // nord1 #3b4252
        Self {
            name: "Nord",
            foreground: Color::Rgb(236, 239, 244), // nord6 #eceff4
            muted_foreground: Color::Rgb(216, 222, 233), // nord4 #d8dee9
            background,
            surface: dim(background, field, 50),
            field,
            primary,
            primary_foreground: Color::Rgb(46, 52, 64), // nord0 #2e3440
            secondary: Color::Rgb(76, 86, 106),         // nord3 #4c566a
            secondary_foreground: Color::Rgb(236, 239, 244), // nord6 #eceff4
            accent: Color::Rgb(180, 142, 173),          // nord15 #b48ead
            destructive: Color::Rgb(191, 97, 106),      // nord11 #bf616a
            destructive_foreground: dim(background, Color::Black, 70),
            warning: Color::Rgb(235, 203, 139), // nord13 #ebcb8b
            // Off-palette: nord3, the palette's own line color, does not clear
            // the boundary floor on nord0, and the next tone up is text.
            border: Color::Rgb(121, 134, 161),
            ring: dim(primary, background, RING_DIM),
            cursor: Color::Rgb(136, 192, 208), // nord8 #88c0d0
        }
    }

    /// The Tokyo Night palette: saturated blues and purples on near-black, from
    /// `folke/tokyonight.nvim`'s `night` variant
    /// (`lua/tokyonight/colors/storm.lua` with the `night.lua` overrides).
    ///
    /// `surface` is off-palette, the midpoint of `bg` and `bg_highlight`: the
    /// variant's own `bg_float` is *darker* than the editor background, and a
    /// dialog would sink into the backdrop it floats over.
    ///
    /// `secondary` is `bg_visual`, the selection fill, rather than
    /// `terminal_black` — the only background tone that keeps a hovered
    /// secondary label readable while still reading as a raised control.
    #[must_use]
    pub const fn tokyo_night() -> Self {
        let primary = Color::Rgb(122, 162, 247); // blue #7aa2f7
        let background = Color::Rgb(26, 27, 38); // bg #1a1b26
        let field = Color::Rgb(41, 46, 66); // bg_highlight #292e42
        Self {
            name: "Tokyo Night",
            foreground: Color::Rgb(192, 202, 245), // fg #c0caf5
            // fg_dark #a9b1d6, a shade up: it has to read on a hovered well.
            muted_foreground: Color::Rgb(171, 179, 216),
            background,
            surface: dim(background, field, 50),
            field,
            primary,
            primary_foreground: Color::Rgb(26, 27, 38), // bg #1a1b26
            secondary: Color::Rgb(40, 52, 87),          // bg_visual #283457
            secondary_foreground: Color::Rgb(192, 202, 245), // fg #c0caf5
            accent: Color::Rgb(187, 154, 247),          // magenta #bb9af7
            destructive: Color::Rgb(247, 118, 142),     // red #f7768e
            destructive_foreground: Color::Rgb(26, 27, 38), // bg #1a1b26
            warning: Color::Rgb(224, 175, 104),         // yellow #e0af68
            border: Color::Rgb(115, 122, 162),          // dark5 #737aa2
            ring: dim(primary, background, RING_DIM),
            cursor: Color::Rgb(122, 162, 247), // blue #7aa2f7
        }
    }

    /// The Solarized Dark palette: low-contrast, carefully balanced, from Ethan
    /// Schoonover's `altercation/solarized` README.
    ///
    /// `surface` is off-palette, 30% of the way from `base03` to `base02`,
    /// because the palette ships no third background tone.
    ///
    /// Text is one rung up the ramp from Schoonover's own dark mapping
    /// (`base2`/`base1` where he uses `base1`/`base0`), which leaves no
    /// headroom for the well ladder to spend. Muted text is a third of the way
    /// from `base1` to `base2`, because `base1` does not read on a hovered well.
    ///
    /// `secondary` is the midpoint of `base02` and `base01`; `base01` itself is
    /// too light to climb from and keep its label. The blue and the red sit so
    /// close to the middle of the ramp that no palette tone reads on them, so
    /// their labels are `base03` deepened and white.
    #[must_use]
    pub const fn solarized() -> Self {
        let primary = Color::Rgb(38, 139, 210); // blue #268bd2
        let background = Color::Rgb(0, 43, 54); // base03 #002b36
        let field = Color::Rgb(7, 54, 66); // base02 #073642
        let base1 = Color::Rgb(147, 161, 161); // #93a1a1
        let base2 = Color::Rgb(238, 232, 213); // #eee8d5
        Self {
            name: "Solarized",
            foreground: base2,
            muted_foreground: dim(base1, base2, 35),
            background,
            surface: dim(background, field, 30),
            field,
            primary,
            primary_foreground: dim(background, Color::Black, 20),
            secondary: dim(field, Color::Rgb(88, 110, 117), 50), // base01 #586e75
            secondary_foreground: Color::Rgb(253, 246, 227),     // base3 #fdf6e3
            accent: Color::Rgb(211, 54, 130),                    // magenta #d33682
            destructive: Color::Rgb(220, 50, 47),                // red #dc322f
            destructive_foreground: Color::Rgb(255, 255, 255),
            warning: Color::Rgb(181, 137, 0),  // yellow #b58900
            border: Color::Rgb(101, 123, 131), // base00 #657b83
            ring: dim(primary, background, RING_DIM),
            cursor: Color::Rgb(44, 168, 159), // cyan #2aa198, lifted to show in a hovered field
        }
    }

    /// A theme solved around a background and a foreground someone else chose —
    /// the terminal's own, a browser's computed style, a user setting.
    ///
    /// Every role is solved rather than picked — the well against its window,
    /// the surface into the gap below it, text and lines against their floors —
    /// in the same integer blend arithmetic the components paint with, so a
    /// color that solves to a floor here measures to the same floor there. A
    /// background too close to the middle of the ramp is deepened toward its
    /// own end until the rest becomes solvable.
    ///
    /// Polarity is not a parameter. A light background derives a light theme:
    /// wells sit *darker* than the screen and deepen from there, filled
    /// controls brighten as they take focus, and text darkens. Nothing in the
    /// call changes; [`crate::color::away_from`] reads it off the background.
    ///
    /// `palette16` is the terminal's own ANSI colors, if the caller has them,
    /// used for the three roles a neutral cannot fill — error, warning, and the
    /// signature accent. Without them those roles come from fixed seeds.
    ///
    /// A pair too close together to carry a UI is not honored verbatim: the
    /// foreground is pushed away from the background until it holds on every
    /// fill it will be painted on. Body text therefore ends up further from what
    /// the terminal reported than anything else in the theme.
    ///
    /// `ratcn::terminal` (feature `termina`) asks the terminal for the pair and
    /// re-solves when it changes.
    ///
    /// ```
    /// use ratatui::style::Color;
    /// use ratcn::Theme;
    ///
    /// fn luminance(color: Color) -> f64 {
    ///     ratcn::color::luminance(color).expect("a derived theme is rgb")
    /// }
    ///
    /// // A light terminal: the well is darker than the screen behind it.
    /// let theme = Theme::adaptive(Color::Rgb(253, 246, 227), Color::Rgb(101, 123, 131), None);
    /// assert!(luminance(theme.field) < luminance(theme.background));
    ///
    /// // A dark one: the same call, the other way round.
    /// let theme = Theme::adaptive(Color::Rgb(10, 10, 10), Color::Rgb(250, 250, 250), None);
    /// assert!(luminance(theme.field) > luminance(theme.background));
    /// ```
    #[must_use]
    pub fn adaptive(background: Color, foreground: Color, palette16: Option<&[Color; 16]>) -> Self {
        let fallback = Self::default_dark();
        let queried_background = blendable(background, fallback.background);
        let queried_text = blendable(foreground, fallback.foreground);
        let away = away_from(queried_background);
        let near = nearest_to(queried_background);

        // A background near the middle of the ramp cannot carry a UI: the well
        // ladder spends contrast climbing away from it, and text has to clear
        // both the background and the rung furthest from it. On `#0040ff` those
        // two demands point opposite ways and neither end can serve both — the
        // ladder leaves 3.31:1 above it and only 3.17:1 below. So the
        // background is deepened toward its own end until the pair becomes
        // solvable, keeping the hue and the polarity the terminal reported
        // while buying back the room the ladder needs. A background that was
        // already workable is not moved at all.
        let solved = (0..=100)
            .map(|deepen| dim(queried_background, near, deepen))
            .find_map(|background| {
                let layers = Layers::solve(background, queried_text, away)?;
                // The hued roles are solved inside the walk, not after it: a
                // mid-gray screen leaves a delete button no shade of red that
                // holds the boundary floor in all three of its states, and the
                // answer to that is a deeper screen, not a worse red.
                let hues = Hues::solve(palette16, &layers, away, near)?;
                Some((layers, hues))
            });
        // The walk ends at an extreme, which always solves. Returning the
        // preset keeps the function panic-free if it ever does not.
        let Some((layers, hues)) = solved else {
            return fallback;
        };

        let labels = [layers.background, layers.foreground];

        let mut theme = fallback;
        theme.name = "Adaptive";
        theme.foreground = layers.foreground;
        theme.muted_foreground = layers.muted_foreground;
        theme.background = layers.background;
        theme.surface = layers.surface;
        theme.field = layers.field;
        theme.primary = layers.primary;
        theme.primary_foreground = best_label(layers.primary, &labels);
        theme.secondary = layers.secondary;
        theme.secondary_foreground = best_label(layers.secondary, &labels);
        theme.accent = hues.accent;
        theme.destructive = hues.destructive;
        theme.destructive_foreground = best_label(hues.destructive, &labels);
        theme.warning = hues.warning;
        theme.border = layers.border;
        theme.ring = layers.ring;
        theme.cursor = layers.foreground;
        theme
    }

    /// Every built-in theme, in a stable order — for a theme picker or a
    /// cycle-themes hotkey.
    ///
    /// The slice is returned rather than a fixed-size array so that adding a
    /// preset does not break callers: index it, iterate it, or take its
    /// `len()`, but do not depend on the count.
    ///
    /// The list holds the authored themes. [`adaptive`](Self::adaptive) solves
    /// one per terminal, so it has no entry here.
    #[must_use]
    pub const fn presets() -> &'static [Self] {
        &PRESETS
    }
}

// The floors a solved theme is built to. They are the same numbers the tests
// hold every theme to; naming them here is what lets the derivation aim at a
// floor instead of at a color someone liked.

/// How close a well may sit to the background before it disappears into it,
/// and how far before it becomes a slab the text budget cannot afford. Every
/// theme in the crate is held to this window, and a solved one aims at
/// [`WELL_TARGET`] inside it.
const WELL_MIN: f64 = 1.10;
/// The far side of the well window.
const WELL_MAX: f64 = 1.35;

/// Where a solved well sits inside the window: in the middle, so the surface
/// has room to split off below it and the rungs have room to climb above it.
/// At the bottom the split stops fitting; at the top the text budget runs out.
const WELL_TARGET: f64 = 1.20;

/// What a dialog needs against the screen: only enough to be a different
/// color, because a dialog also has a ring around it, pinned at [`LINE_FLOOR`].
const SURFACE_MIN: f64 = 1.03;

/// The smallest change that is a change. Below this a focus or hover state is
/// in the numbers but not on the screen.
const VISIBLE_STEP: f64 = 1.1;

/// How far muted text has to sit from body text to be a second register rather
/// than a rounding error.
///
/// Higher than [`VISIBLE_STEP`], because two fills a step apart are read as one
/// surface changing state while two *texts* a step apart are read as the same
/// text. It is set just under the tightest a preset gets — Nord has the least
/// room between its two Snow Storm tones, at 1.17:1.
const MUTED_STEP: f64 = 1.15;

/// How far a neutral fill sits from the background. Near enough to the far end
/// that a label of the background's own tone reads on it, which is what makes
/// `primary` a neutral rather than a hue: a solved theme has no reason to
/// prefer one of the terminal's accents, and every reason to avoid one whose
/// derived states it cannot predict.
const NEUTRAL_FILL_SHIFT: u16 = 90;

/// How far a quiet fill (`secondary`) sits from the background — far enough to
/// read as a control, near enough to stay quiet next to `primary`.
const QUIET_FILL_SHIFT: u16 = 13;

/// The contrast between two colors, or 0.0 when one cannot be measured — a
/// value no floor accepts, so an unreadable color can never satisfy a solver.
fn contrast_or_zero(a: Color, b: Color) -> f64 {
    contrast(a, b).unwrap_or(0.0)
}

/// The first blend of `from` toward `toward` that satisfies `ok`, or the whole
/// way when nothing does.
///
/// Solving by walking the same integer percentages [`dim`] blends in is the
/// point: a color found here is a color the components can reach, rounded
/// exactly as they round it.
fn first_blend(from: Color, toward: Color, ok: impl Fn(Color) -> bool) -> Color {
    (0..=100)
        .map(|amount| dim(from, toward, amount))
        .find(|blend| ok(*blend))
        .unwrap_or_else(|| dim(from, toward, 100))
}

/// Every neutral a theme is built from, solved together because they constrain
/// each other.
///
/// The well is placed against the background, the rungs climb from the well,
/// and the text has to clear the furthest of them — while `primary` has to
/// carry a boundary floor of its own, since the focus ring is derived from it.
/// [`Layers::solve`] answering `None` is what tells the caller this background
/// cannot carry a theme, whichever of those demands is the one it cannot meet.
struct Layers {
    background: Color,
    surface: Color,
    field: Color,
    secondary: Color,
    primary: Color,
    ring: Color,
    border: Color,
    foreground: Color,
    muted_foreground: Color,
}

impl Layers {
    fn solve(background: Color, queried_text: Color, away: Color) -> Option<Self> {
        let field = solve_well(background, away);
        let surface = solve_surface(background, field);
        let rungs = well_rungs(field, away);
        // A saturated background fails here rather than later: a channel
        // already at the ceiling cannot move, so `#0080ff` climbs its ladder in
        // steps of 1.04:1 — present in the arithmetic, invisible on screen.
        // Refusing the background is what sends the caller back to deepen it.
        if !(WELL_MIN..=WELL_MAX).contains(&contrast_or_zero(field, background))
            || !climbs_visibly(background, &[field, rungs[0], rungs[1], rungs[2]])
        {
            return None;
        }

        // Text lands on more than the well: the screen itself and the raised
        // surface carry it too, and the well's three rungs are the fills that
        // sit furthest from the background.
        //
        // A button's focus and hover fills are not listed: a button re-solves
        // its label for them.
        let secondary = dim(background, away, QUIET_FILL_SHIFT);
        let backdrops = [background, surface, rungs[0], rungs[1], rungs[2]];

        let (foreground, muted_foreground) = solve_text(queried_text, background, &backdrops)?;

        // `primary` is placed, not searched for: the background shifted
        // [`NEUTRAL_FILL_SHIFT`] toward the far end, which is what makes it a
        // neutral rather than one of the terminal's accents.
        let primary = dim(background, away, NEUTRAL_FILL_SHIFT);
        let ring = ring_of(primary, background, surface)?;
        let border = first_blend(background, away, |line| {
            contrast_or_zero(line, background) >= LINE_FLOOR
                && contrast_or_zero(line, surface) >= LINE_FLOOR
        });
        // On a saturated mid-tone the border can climb all the way to `primary`
        // and vanish on it, and text dimmed for a disabled control can end up
        // on the wrong side of the screen behind it.
        let (disabled, _) = disabled_well(muted_foreground, field, surface);
        if contrast_or_zero(border, primary) < VISIBLE_STEP
            || contrast_or_zero(disabled, background) < DISABLED_FLOOR
        {
            return None;
        }

        Some(Self {
            background,
            surface,
            field,
            secondary,
            primary,
            ring,
            border,
            foreground,
            muted_foreground,
        })
    }
}

/// Muted text for a given body text: the dimmest blend toward the background
/// that still reads, still recedes, and is still visibly a different color.
///
/// Contrast against the worst of several backdrops is not monotone in the
/// blend: `#00ff40` dips below the floor partway and comes back, so a single
/// walk stopping at the first failure returns a "muted" text more contrasty
/// than the body text it came from. The walk is therefore coarse to
/// fine — a pass in tens finds the dimmest decade that holds, and a fine pass
/// inside it takes amounts while they hold. Both passes can be stepped over by
/// a dip, so the answer may sit a few channel steps short of what checking all
/// hundred amounts would find. What it cannot be is invalid — every amount
/// returned is one `holds` accepted.
fn recedes_from(
    foreground: Color,
    background: Color,
    readable: &impl Fn(Color) -> bool,
) -> Option<Color> {
    let reach = contrast_or_zero(foreground, background);
    let holds = |muted: Color| {
        readable(muted)
            && contrast_or_zero(muted, background) < reach
            && contrast_or_zero(muted, foreground) >= MUTED_STEP
    };
    // Coarse first, then refine: a coarse pass finds the window and a fine pass
    // finds the edge inside it. Anything the coarse pass steps over is a
    // slightly less dim muted, never an invalid one.
    let coarse = (0..=10)
        .rev()
        .map(|step| step * 10)
        .find(|amount| holds(dim(foreground, background, *amount)))?;
    (coarse..coarse + 10)
        .map(|amount| dim(foreground, background, amount))
        .take_while(|muted| holds(*muted))
        .last()
        .or_else(|| Some(dim(foreground, background, coarse)))
}

/// A focus ring for a given `primary`: softened toward the background like a
/// preset's, but only as far as it can go while still reading as a boundary
/// against both the screen and the surface it frames.
///
/// `None` means no softening works, including none at all — which is a fact
/// about `primary`, and why `primary` is solved against this rather than placed
/// and hoped for.
fn ring_of(primary: Color, background: Color, surface: Color) -> Option<Color> {
    (0..=RING_DIM)
        .map(|softening| dim(primary, background, softening))
        .take_while(|ring| {
            contrast_or_zero(*ring, background) >= LINE_FLOOR
                && contrast_or_zero(*ring, surface) >= LINE_FLOOR
        })
        .last()
}

/// The well: the first tone away from the background that reaches
/// [`WELL_TARGET`]. The window's floor is 1.10 and this aims past it, because
/// the surface has to fit underneath.
fn solve_well(background: Color, away: Color) -> Color {
    first_blend(background, away, |field| {
        contrast_or_zero(field, background) >= WELL_TARGET
    })
}

/// The surface: the first tone between the background and the well that is
/// distinct from the background and still leaves the well distinct from it.
///
/// Blending toward the well rather than toward an extreme is what keeps it
/// *between* them on either polarity, which is the ordering the tests assert.
fn solve_surface(background: Color, field: Color) -> Color {
    first_blend(background, field, |surface| {
        contrast_or_zero(surface, background) >= SURFACE_MIN
            && contrast_or_zero(field, surface) >= WELL_MIN
    })
}

/// Whether each of these is a visible step further from the background than the
/// one before it — the ladder's own invariant, checked while it is being solved
/// rather than after it is painted.
fn climbs_visibly(background: Color, ladder: &[Color]) -> bool {
    let mut previous = background;
    for rung in ladder {
        if contrast_or_zero(*rung, previous) < VISIBLE_STEP {
            return false;
        }
        previous = *rung;
    }
    true
}

/// The three fills a list derives from a well, in the order it climbs them.
/// Solving against these rather than against the well is the difference between
/// text that reads at rest and text that reads on the cursor row.
fn well_rungs(field: Color, away: Color) -> [Color; 3] {
    [FIELD_FOCUS_STEP, FIELD_HOVER_STEP, ROW_FOCUS_STEP].map(|ratio| step(field, away, ratio))
}

/// The worst contrast `text` has against any of `backdrops`, where a pair that
/// cannot be measured scores 0.0 as [`contrast_or_zero`] does.
fn worst_contrast(text: Color, backdrops: &[Color]) -> f64 {
    backdrops
        .iter()
        .map(|backdrop| contrast_or_zero(text, *backdrop))
        .fold(f64::INFINITY, f64::min)
}

/// Body text and the muted text below it, pushed away from `background` until
/// both hold their floors.
///
/// Taking the least push that clears the floor leaves body text sitting exactly
/// on it, with no room underneath, and every muted role — list rows at rest,
/// placeholders, dialog descriptions, toast bodies — collapses onto it. So the
/// walk asks for a push that clears the floor *and* leaves muted text somewhere
/// below. It runs coarse to fine, and tries both ends, so the push that wins is
/// the smallest one: body text stays as close as it can to what the terminal
/// reported.
fn solve_text(
    queried_text: Color,
    background: Color,
    backdrops: &[Color],
) -> Option<(Color, Color)> {
    let readable = |text: Color| worst_contrast(text, backdrops) >= TEXT_FLOOR;
    // The furthest rung is the cursor row, which paints body text alone.
    let muted_readable =
        |text: Color| worst_contrast(text, &backdrops[..backdrops.len() - 1]) >= TEXT_FLOOR;
    let pushed = |amount: u16| {
        [Color::White, Color::Black]
            .into_iter()
            .map(|end| dim(queried_text, end, amount))
            .filter(|text| readable(*text))
            .find_map(|text| Some((text, recedes_from(text, background, &muted_readable)?)))
    };
    let coarse = (0..=20)
        .map(|step| step * 5)
        .find(|amount| pushed(*amount).is_some())?;
    (coarse.saturating_sub(4)..=coarse).find_map(pushed)
}

/// A label for a fill: the first candidate that holds [`TEXT_FLOOR`] on it,
/// preferring the theme's own tones over the extremes, one of which always
/// does.
///
/// Only the resting fill counts. A control re-solves its label for the fills it
/// moves to (see [`crate::color::state_colors`]), so the hue does not have to
/// be bent until one label survives all of them.
fn best_label(fill: Color, candidates: &[Color]) -> Color {
    // The extremes are written as channels, not as `Color::White`/`Color::Black`:
    // those are named colors, measured here through the VGA table but painted
    // as whatever the terminal's ANSI 0 and 15 happen to be. The label that was
    // measured has to be the label that gets drawn.
    let (white, black) = (Color::Rgb(255, 255, 255), Color::Rgb(0, 0, 0));
    candidates
        .iter()
        .copied()
        .chain([white])
        .find(|label| contrast_or_zero(*label, fill) >= TEXT_FLOOR)
        .unwrap_or(black)
}

/// The three roles a neutral cannot fill, solved from the terminal's palette
/// when there is one.
struct Hues {
    accent: Color,
    destructive: Color,
    warning: Color,
}

impl Hues {
    /// ANSI bright red, yellow, and magenta — the palette entries whose meaning
    /// is fixed by convention rather than by taste.
    ///
    /// The convention is not universal: Solarized repurposes the bright half,
    /// putting orange in slot 9 and a base gray in slot 11, so `warning`
    /// derives to a gray that clears every floor and stays distinct while
    /// reading as no warning at all.
    const RED: usize = 9;
    const YELLOW: usize = 11;
    const MAGENTA: usize = 13;

    fn solve(
        palette16: Option<&[Color; 16]>,
        layers: &Layers,
        away: Color,
        near: Color,
    ) -> Option<Self> {
        let from_palette = |index: usize, seed: Color| {
            palette16
                .and_then(|palette| resolve_rgb(palette[index]).map(|_| palette[index]))
                .unwrap_or(seed)
        };
        // A palette's own accents are chosen to be read as text on the
        // background, and a dialog sits a little nearer to them. Each is walked
        // toward the readable end until it clears the boundary floor there, so
        // an unusable hue becomes a usable one of the same family rather than
        // being replaced by a neutral.
        //
        // A hue that is also a fill has to hold that floor while focused too:
        // focus walks a fill back toward the screen. Hover walks it further,
        // but a hovered control has the pointer on it to say where it is.
        let repair = |hue: Color, is_a_fill: bool, taken: &[Color]| {
            (0..=100)
                .map(|amount| dim(hue, away, amount))
                .find(|candidate| {
                    let nearest = if is_a_fill {
                        step(*candidate, near, FOCUS_STEP)
                    } else {
                        *candidate
                    };
                    !taken.contains(candidate)
                        && contrast_or_zero(nearest, layers.surface) >= LINE_FLOOR
                })
        };
        // A role whose slot cannot give a color of its own falls back to the
        // seed: a terminal with black in every slot is still a terminal with a
        // background, and giving up on it would throw that away.
        let solve = |index: usize, seed: Color, is_a_fill: bool, taken: &[Color]| {
            repair(from_palette(index, seed), is_a_fill, taken)
                .or_else(|| repair(seed, is_a_fill, taken))
        };
        // Solved in turn, each refusing the answers already given: a palette
        // whose red slot holds a yellow repairs both roles to the same color
        // otherwise, and an error that looks like a warning is worse than
        // either being slightly off-hue.
        let destructive = solve(Self::RED, Color::Rgb(255, 100, 103), true, &[])?;
        let warning = solve(
            Self::YELLOW,
            Color::Rgb(250, 204, 21),
            false,
            &[destructive],
        )?;
        let accent = solve(
            Self::MAGENTA,
            Color::Rgb(139, 92, 246),
            false,
            &[destructive, warning],
        )?;
        Some(Self {
            accent,
            destructive,
            warning,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::{HOVER_STEP, LINE_FOCUS_STEP, LINE_HOVER_STEP};
    use crate::{
        BarChartStyle, ButtonStyle, ButtonVariant, CheckboxStyle, CommandPaletteStyle, CycleStyle,
        DialogStyle, InputStyle, ListStyle, MenuStyle, SelectStyle, SliderStyle, TableStyle,
        TabsStyle, TextAreaStyle, ToasterStyle, TooltipStyle, TreeStyle,
    };

    /// A backdrop the crate cannot measure scores a ratio no floor accepts, so
    /// an unmeasurable color can never satisfy a solver. Skipping it instead
    /// would let an all-unmeasurable list score [`f64::INFINITY`] and pass.
    #[test]
    fn text_on_a_backdrop_with_no_channels_passes_no_floor() {
        let white = Color::Rgb(255, 255, 255);
        let unmeasurable = worst_contrast(white, &[Color::Reset]);
        let mixed = worst_contrast(white, &[Color::Rgb(0, 0, 0), Color::Reset]);

        assert!(unmeasurable < TEXT_FLOOR, "scored {unmeasurable}");
        assert!(
            mixed < TEXT_FLOOR,
            "one unmeasurable backdrop is enough to fail: scored {mixed}"
        );
    }

    /// The crate's own luminance, insisting on a color it can read. Every
    /// theme measured here paints in colors the derivation solved against the
    /// same function, so an unreadable one is a bug in the caller, not a case
    /// to tolerate.
    fn luminance(color: Color) -> f64 {
        crate::color::luminance(color).expect("a measured theme color has channels")
    }

    fn contrast(a: Color, b: Color) -> f64 {
        crate::color::contrast(a, b).expect("a measured theme pair has channels")
    }

    /// A border is a UI boundary, so WCAG 2.1 non-text contrast (1.4.11) is the
    /// floor against what it sits on.
    ///
    /// The ring is measured against the surface as well, because a dialog frame
    /// is drawn around one and the dialog title is painted in it. That title is
    /// the one piece of text held to the boundary floor rather than the text
    /// floor: it is the ring doing double duty, and holding it to the text floor
    /// would mean no palette could tint its dialog frames with its own accent.
    ///
    /// The border is measured against the background only. Against the surface
    /// it is a weaker line, and pinning that would mean retuning the theme the
    /// others are tuned against.
    fn check_lines(theme: &Theme) {
        let input = InputStyle::from_theme(theme);
        for (role, line, backdrop) in [
            ("border", theme.border, theme.background),
            ("border on a dialog", theme.border, theme.surface),
            ("ring", theme.ring, theme.background),
            ("ring on the surface it frames", theme.ring, theme.surface),
            (
                "caret in a hovered field",
                input.cursor_background,
                input.hovered_background,
            ),
        ] {
            let ratio = contrast(line, backdrop);
            assert!(
                ratio >= LINE_FLOOR,
                "{} {role} contrast is {ratio:.2}:1, below the {LINE_FLOOR}:1 floor",
                theme.name
            );
        }
    }

    /// Every preset whose colors are ours to measure. The terminal preset
    /// inherits the user's own ANSI palette, so none of these floors apply
    /// to it.
    fn measurable_presets() -> impl Iterator<Item = &'static Theme> {
        Theme::presets()
            .iter()
            .filter(|theme| theme.name != "Terminal")
    }

    /// Every invariant a theme has to hold, whatever produced it.
    ///
    /// The checks are written against one theme rather than looped over the
    /// presets, so that a theme nobody authored is held to the same bar.
    fn check_every_invariant(theme: &Theme) {
        check_lines(theme);
        check_well_window(theme);
        check_surface_ordering(theme);
        check_well_ladder(theme);
        check_severity_accents(theme);
        check_fill_states_stay_on_the_page(theme);
        check_control_fills(theme);
        check_select_tracks_the_list(theme);
        check_menu_tracks_the_select(theme);
        check_table_tracks_the_list(theme);
        check_tree_tracks_the_list(theme);
        check_palette_tracks_the_list(theme);
        check_disabled_tracks_the_list(theme);
        check_select_tracks_the_input(theme);
        check_muted_recedes(theme);
        check_accents_are_distinct(theme);
        check_cursor_is_visible(theme);
        check_disabled(theme);
        check_selected_markers(theme);
        check_text(theme);
    }

    #[test]
    fn every_preset_holds_every_invariant() {
        for theme in measurable_presets() {
            check_every_invariant(theme);
        }
    }

    /// A terminal palette of the 16 named colors, which resolve through the VGA
    /// table — the worst realistic input, since its red is `#ff0000` and its
    /// yellow `#ffff00`.
    fn vga_palette() -> [Color; 16] {
        [
            Color::Black,
            Color::Red,
            Color::Green,
            Color::Yellow,
            Color::Blue,
            Color::Magenta,
            Color::Cyan,
            Color::Gray,
            Color::DarkGray,
            Color::LightRed,
            Color::LightGreen,
            Color::LightYellow,
            Color::LightBlue,
            Color::LightMagenta,
            Color::LightCyan,
            Color::White,
        ]
    }

    /// A palette with one hue in all three slots the derivation reads.
    ///
    /// Terminals really do ship these — monochrome and near-monochrome themes
    /// put the same tone in most of the sixteen — and without one the roles
    /// repair to the same color and nothing says an error may not look exactly
    /// like a warning.
    fn monochrome_palette() -> [Color; 16] {
        [Color::Rgb(200, 180, 40); 16]
    }

    /// A palette in the register terminals actually ship: muted, mid-luminance
    /// hues, which are harder than the VGA ones because they start closer to
    /// the floors they have to clear.
    fn muted_palette() -> [Color; 16] {
        let hue = |r, g, b| Color::Rgb(r, g, b);
        [
            hue(40, 42, 54),
            hue(191, 97, 106),
            hue(163, 190, 140),
            hue(235, 203, 139),
            hue(94, 129, 172),
            hue(180, 142, 173),
            hue(136, 192, 208),
            hue(216, 222, 233),
            hue(76, 86, 106),
            hue(191, 97, 106),
            hue(163, 190, 140),
            hue(235, 203, 139),
            hue(129, 161, 193),
            hue(180, 142, 173),
            hue(143, 188, 187),
            hue(236, 239, 244),
        ]
    }

    /// Terminals as people set them up: a background, a foreground and the
    /// sixteen colors, some light and some dark, from desktop themes and from
    /// xterm. The first four paint ANSI black as the background and gray as the
    /// text, and three of those have no brighter cyan than cyan.
    #[expect(clippy::unreadable_literal, reason = "colors as palettes write them")]
    fn desktop_terminals() -> Vec<(&'static str, Color, Color, [Color; 16])> {
        [
            (
                "catppuccin-latte",
                0xeff1f5,
                0x4c4f69,
                [
                    0xeff1f5, 0xd20f39, 0x40a02b, 0xdf8e1d, 0x1e66f5, 0xea76cb, 0x179299, 0x4c4f69,
                    0xacb0be, 0xd20f39, 0x40a02b, 0xdf8e1d, 0x1e66f5, 0xea76cb, 0x179299, 0x4c4f69,
                ],
            ),
            (
                "rose-pine",
                0xfaf4ed,
                0x575279,
                [
                    0xfaf4ed, 0xb4637a, 0x286983, 0xea9d34, 0x56949f, 0x907aa9, 0xd7827e, 0x575279,
                    0xcecacd, 0xb4637a, 0x286983, 0xea9d34, 0x56949f, 0x907aa9, 0xd7827e, 0x575279,
                ],
            ),
            (
                "miasma",
                0x222222,
                0xc2c2b0,
                [
                    0x222222, 0x685742, 0x5f875f, 0xb36d43, 0x78824b, 0xbb7744, 0xc9a554, 0xc2c2b0,
                    0x666666, 0x685742, 0x5f875f, 0xb36d43, 0x78824b, 0xbb7744, 0xc9a554, 0xc2c2b0,
                ],
            ),
            (
                "nord",
                0x2e3440,
                0xd8dee9,
                [
                    0x2e3440, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x88c0d0, 0xd8dee9,
                    0x4c566a, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x8fbcbb, 0xd8dee9,
                ],
            ),
            (
                "xterm, dark",
                0x000000,
                0xe5e5e5,
                [
                    0x000000, 0xcd0000, 0x00cd00, 0xcdcd00, 0x0000ee, 0xcd00cd, 0x00cdcd, 0xe5e5e5,
                    0x7f7f7f, 0xff0000, 0x00ff00, 0xffff00, 0x5c5cff, 0xff00ff, 0x00ffff, 0xffffff,
                ],
            ),
            (
                "xterm, light",
                0xffffff,
                0x000000,
                [
                    0x000000, 0xcd0000, 0x00cd00, 0xcdcd00, 0x0000ee, 0xcd00cd, 0x00cdcd, 0xe5e5e5,
                    0x7f7f7f, 0xff0000, 0x00ff00, 0xffff00, 0x5c5cff, 0xff00ff, 0x00ffff, 0xffffff,
                ],
            ),
            (
                "Solarized Light",
                0xfdf6e3,
                0x657b83,
                [
                    0x073642, 0xdc322f, 0x859900, 0xb58900, 0x268bd2, 0xd33682, 0x2aa198, 0xeee8d5,
                    0x002b36, 0xcb4b16, 0x586e75, 0x657b83, 0x839496, 0x6c71c4, 0x93a1a1, 0xfdf6e3,
                ],
            ),
        ]
        .into_iter()
        .map(|(name, background, foreground, palette)| {
            (
                name,
                Color::from_u32(background),
                Color::from_u32(foreground),
                palette.map(Color::from_u32),
            )
        })
        .collect()
    }

    /// The (background, foreground) pairs the derivation is swept over.
    ///
    /// The named cases are the ones with a story: every preset's own pair, the
    /// four corners of the polarity square, Solarized Light exactly as a
    /// terminal reports it, and pairs no palette should be able to impose — a
    /// foreground equal to its background, two grays a hair apart, and colors
    /// with no channels at all. The lattice behind them is there to catch what
    /// nobody thought to name.
    fn derivation_grid() -> Vec<(Color, Color)> {
        let mut cases: Vec<(Color, Color)> = Theme::presets()
            .iter()
            .map(|theme| (theme.background, theme.foreground))
            .collect();
        cases.extend([
            (Color::Rgb(0, 0, 0), Color::Rgb(255, 255, 255)),
            (Color::Rgb(255, 255, 255), Color::Rgb(0, 0, 0)),
            (Color::Rgb(0, 0, 0), Color::Rgb(0, 0, 0)),
            (Color::Rgb(255, 255, 255), Color::Rgb(255, 255, 255)),
            // Solarized Light's real pair, the one the low-contrast repair
            // fires on.
            (Color::Rgb(253, 246, 227), Color::Rgb(101, 123, 131)),
            // Solarized Dark's real pair.
            (Color::Rgb(0, 43, 54), Color::Rgb(131, 148, 150)),
            (Color::Rgb(128, 128, 128), Color::Rgb(138, 138, 138)),
            (Color::Rgb(48, 48, 48), Color::Rgb(48, 48, 48)),
            (Color::Rgb(118, 118, 118), Color::Rgb(120, 120, 120)),
            (Color::Reset, Color::Reset),
            (Color::Indexed(4), Color::Indexed(7)),
        ]);
        // Named regression cases, so a failure is reported by name rather than
        // by lattice coordinate.
        cases.extend([
            (Color::Rgb(177, 179, 15), Color::Rgb(0, 0, 0)),
            (Color::Rgb(55, 42, 65), Color::Rgb(255, 255, 255)),
            (Color::Rgb(60, 58, 77), Color::Rgb(255, 255, 255)),
            (Color::Rgb(0, 255, 64), Color::Rgb(0, 0, 0)),
            (Color::Rgb(0, 64, 255), Color::Rgb(255, 191, 0)),
            (Color::Rgb(0, 128, 255), Color::Rgb(255, 127, 0)),
            // Saturated mid-tones, where red text has to be dark: the darkest
            // fill is the hard one, not the hovered one.
            (Color::Rgb(221, 17, 238), Color::Rgb(255, 255, 255)),
            (Color::Rgb(46, 52, 64), Color::Rgb(236, 239, 244)),
        ]);
        let steps = [0_u8, 64, 128, 192, 255];
        for red in steps {
            for green in steps {
                for blue in steps {
                    let background = Color::Rgb(red, green, blue);
                    cases.push((background, Color::Rgb(255 - red, 255 - green, 255 - blue)));
                    cases.push((background, Color::Rgb(128, 128, 128)));
                }
            }
        }
        cases
    }

    /// The screen stays the caller's, whatever the solvers had to do to make it
    /// workable.
    ///
    /// Passing the floors is not enough on its own: a derivation that gave up
    /// and returned the crate's own background would pass every one of them
    /// while throwing away the color the terminal actually reported. So the
    /// derived background has to be the queried one, or the queried one
    /// deepened toward its own end.
    ///
    /// The expected deepening is spelled out here with its own literal
    /// comparison rather than by calling [`nearest_to`], so the test cannot
    /// agree with the derivation by construction.
    fn check_background_is_the_one_asked_for(theme: &Theme, queried: Color) {
        let Some(queried) = resolve_rgb(queried).map(|(r, g, b)| Color::Rgb(r, g, b)) else {
            // A color with no channels is the one input replaced outright,
            // because there is nothing to deepen.
            assert_eq!(
                theme.background,
                Theme::default_dark().background,
                "{}: an unreadable background derived something other than the crate's own",
                theme.name
            );
            return;
        };
        let own_end = if luminance(queried) > 0.5 {
            Color::Rgb(255, 255, 255)
        } else {
            Color::Rgb(0, 0, 0)
        };
        let deepened = (0..=100)
            .map(|amount| dim(queried, own_end, amount))
            .any(|candidate| candidate == theme.background);
        assert!(
            deepened,
            "{}: derived {:?} from a queried {queried:?}, which is neither it nor a deepening \
             of it toward {own_end:?}",
            theme.name, theme.background
        );
        assert_eq!(
            luminance(theme.background) > 0.5,
            luminance(queried) > 0.5,
            "{}: derived a {} background from a {} one",
            theme.name,
            if luminance(theme.background) > 0.5 {
                "light"
            } else {
                "dark"
            },
            if luminance(queried) > 0.5 {
                "light"
            } else {
                "dark"
            },
        );
    }

    /// A solved theme is made of channels, not names.
    ///
    /// Every floor above is measured through the VGA table, which is a
    /// stand-in: `Color::White` measures as `#ffffff` and paints as whatever
    /// the terminal's ANSI 15 is — `#fdf6e3` on a Solarized palette. A named
    /// color anywhere in a derived theme means the ratio that was proven is not
    /// the ratio on the screen, which is the one thing this whole derivation
    /// exists to avoid.
    fn check_theme_is_written_in_channels(theme: &Theme) {
        for (role, color) in [
            ("foreground", theme.foreground),
            ("muted_foreground", theme.muted_foreground),
            ("background", theme.background),
            ("surface", theme.surface),
            ("field", theme.field),
            ("primary", theme.primary),
            ("primary_foreground", theme.primary_foreground),
            ("secondary", theme.secondary),
            ("secondary_foreground", theme.secondary_foreground),
            ("accent", theme.accent),
            ("destructive", theme.destructive),
            ("destructive_foreground", theme.destructive_foreground),
            ("warning", theme.warning),
            ("border", theme.border),
            ("ring", theme.ring),
            ("cursor", theme.cursor),
        ] {
            assert!(
                matches!(color, Color::Rgb(_, _, _)),
                "{}: {role} is {color:?}, a name the terminal owns rather than the channels \
                 that were measured",
                theme.name
            );
        }
    }

    /// A hued role stays the palette's hue, walked toward one end.
    ///
    /// Without this, which palette slot feeds which role is unpinned: reading
    /// the red from the yellow's index produces a theme that passes every
    /// contrast floor and calls a yellow "destructive". The ray is the same
    /// shape the background check uses — the derivation is only allowed to walk
    /// a reported color toward an extreme, never to substitute one.
    fn check_hues_come_from_the_palette(theme: &Theme, palette: &[Color; 16], away: Color) {
        for (role, derived, slot) in [
            ("destructive", theme.destructive, 9),
            ("warning", theme.warning, 11),
            ("accent", theme.accent, 13),
        ] {
            let from_slot = (0..=100)
                .map(|amount| dim(palette[slot], away, amount))
                .any(|candidate| candidate == derived);
            assert!(
                from_slot,
                "{}: {role} is {derived:?}, which is not palette slot {slot} ({:?}) walked \
                 toward {away:?}",
                theme.name, palette[slot]
            );
        }
    }

    /// The derivation is total: every pair, with or without a palette to take
    /// hues from, has to produce a theme that passes what the presets pass.
    ///
    /// Each derived theme is renamed after the pair that produced it, so a
    /// failure names the input.
    #[test]
    fn every_derived_theme_holds_every_invariant() {
        let (vga, muted, monochrome) = (vga_palette(), muted_palette(), monochrome_palette());
        for (background, foreground) in derivation_grid() {
            for (label, palette) in [
                ("no palette", None),
                ("vga palette", Some(&vga)),
                ("muted palette", Some(&muted)),
                ("monochrome palette", Some(&monochrome)),
            ] {
                let mut theme = Theme::adaptive(background, foreground, palette);
                theme.name = Box::leak(
                    format!("adaptive({foreground:?} on {background:?}, {label})").into_boxed_str(),
                );
                check_every_invariant(&theme);
                check_background_is_the_one_asked_for(&theme, background);
                check_theme_is_written_in_channels(&theme);
                if let Some(palette) = palette {
                    check_hues_come_from_the_palette(&theme, palette, away_from(theme.background));
                }
            }
        }
    }

    /// The same, for terminals whose three parts come from one theme.
    #[test]
    fn desktop_terminals_solve_to_themes_that_hold_every_invariant() {
        for (name, background, foreground, palette) in desktop_terminals() {
            let mut theme = Theme::adaptive(background, foreground, Some(&palette));
            theme.name = name;
            check_every_invariant(&theme);
            assert_eq!(theme.background, background, "{name}");
        }
    }

    /// Every slot can hold one color, and it can be the one the text has. That
    /// says nothing against the background, which used to be thrown away.
    #[test]
    fn a_palette_with_no_hues_keeps_the_terminals_background() {
        let (black, white) = (Color::Rgb(0, 0, 0), Color::Rgb(255, 255, 255));
        for (background, foreground, slots) in [
            (white, black, black),
            (Color::Rgb(239, 241, 245), Color::Rgb(76, 79, 105), black),
            (Color::Rgb(0, 43, 54), white, white),
            (black, white, white),
        ] {
            let theme = Theme::adaptive(background, foreground, Some(&[slots; 16]));
            assert_eq!(theme.background, background, "{slots:?} in every slot");
            check_every_invariant(&theme);
        }
    }

    /// A pair that already works is honored verbatim.
    ///
    /// The low-contrast policy is a repair, and a repair that fires when
    /// nothing is broken is a theme that ignores what the terminal reported.
    /// The text guard is written to take the *least* push that clears the
    /// floors, so on a workable pair the least push is none — these five pairs
    /// are workable, and each has to come back out as it went in.
    #[test]
    fn a_workable_foreground_is_returned_unchanged() {
        for (background, foreground) in [
            (Color::Rgb(10, 10, 10), Color::Rgb(250, 250, 250)),
            (Color::Rgb(0, 0, 0), Color::Rgb(255, 255, 255)),
            (Color::Rgb(255, 255, 255), Color::Rgb(0, 0, 0)),
            (Color::Rgb(0, 43, 54), Color::Rgb(238, 232, 213)),
            (Color::Rgb(17, 17, 27), Color::Rgb(205, 214, 244)),
        ] {
            let derived = Theme::adaptive(background, foreground, None).foreground;
            assert_eq!(
                derived, foreground,
                "adaptive({foreground:?} on {background:?}) moved a foreground that already \
                 worked, to {derived:?}"
            );
        }
    }

    /// What six real terminal pairs solve to, value by value.
    ///
    /// The floor properties only ask whether a derived color clears its floor,
    /// so a drift that still clears every floor is invisible to them; these
    /// literals are what sees it. They are also what notices if the minimal-push
    /// refinement in [`solve_text`] is lost, since a coarse-only walk lands body
    /// text further from the queried foreground than what is recorded here.
    #[test]
    fn named_pairs_solve_to_these_values() {
        // Per case: the queried (background, foreground), then the solved
        // (foreground, muted_foreground, background, surface, field, primary,
        // border).
        for (name, queried, expected) in [
            (
                "Solarized Light",
                (Color::Rgb(253, 246, 227), Color::Rgb(101, 123, 131)),
                (
                    Color::Rgb(49, 60, 64),
                    Color::Rgb(69, 79, 80),
                    Color::Rgb(253, 246, 227),
                    Color::Rgb(249, 242, 224),
                    Color::Rgb(230, 224, 207),
                    Color::Rgb(25, 25, 23),
                    Color::Rgb(144, 140, 129),
                ),
            ),
            (
                "Tokyo Night",
                (Color::Rgb(26, 27, 38), Color::Rgb(192, 202, 245)),
                (
                    Color::Rgb(192, 202, 245),
                    Color::Rgb(165, 174, 212),
                    Color::Rgb(26, 27, 38),
                    Color::Rgb(29, 30, 40),
                    Color::Rgb(42, 43, 53),
                    Color::Rgb(232, 232, 233),
                    Color::Rgb(104, 105, 112),
                ),
            ),
            (
                "Gruvbox Light",
                (Color::Rgb(251, 241, 199), Color::Rgb(60, 56, 54)),
                (
                    Color::Rgb(59, 55, 53),
                    Color::Rgb(78, 74, 68),
                    Color::Rgb(251, 241, 199),
                    Color::Rgb(247, 237, 196),
                    Color::Rgb(228, 219, 181),
                    Color::Rgb(25, 24, 20),
                    Color::Rgb(141, 135, 111),
                ),
            ),
            (
                "black on white",
                (Color::Rgb(255, 255, 255), Color::Rgb(0, 0, 0)),
                (
                    Color::Rgb(0, 0, 0),
                    Color::Rgb(82, 82, 82),
                    Color::Rgb(255, 255, 255),
                    Color::Rgb(251, 251, 251),
                    Color::Rgb(232, 232, 232),
                    Color::Rgb(26, 26, 26),
                    Color::Rgb(145, 145, 145),
                ),
            ),
            (
                "the crate's dark reference",
                (Color::Rgb(10, 10, 10), Color::Rgb(250, 250, 250)),
                (
                    Color::Rgb(250, 250, 250),
                    Color::Rgb(164, 164, 164),
                    Color::Rgb(10, 10, 10),
                    Color::Rgb(15, 15, 15),
                    Color::Rgb(32, 32, 32),
                    Color::Rgb(231, 231, 231),
                    Color::Rgb(96, 96, 96),
                ),
            ),
            (
                // Mid-ramp: the background is deepened before anything else
                // solves, so every value below is read off a screen the caller
                // did not ask for.
                "amber on mid-ramp blue",
                (Color::Rgb(0, 64, 255), Color::Rgb(255, 191, 0)),
                (
                    Color::Rgb(255, 254, 250),
                    Color::Rgb(222, 227, 241),
                    Color::Rgb(0, 46, 184),
                    Color::Rgb(4, 50, 185),
                    Color::Rgb(23, 65, 190),
                    Color::Rgb(230, 234, 248),
                    Color::Rgb(117, 142, 217),
                ),
            ),
        ] {
            let theme = Theme::adaptive(queried.0, queried.1, None);
            for (role, derived, want) in [
                ("foreground", theme.foreground, expected.0),
                ("muted_foreground", theme.muted_foreground, expected.1),
                ("background", theme.background, expected.2),
                ("surface", theme.surface, expected.3),
                ("field", theme.field, expected.4),
                ("primary", theme.primary, expected.5),
                ("border", theme.border, expected.6),
            ] {
                assert_eq!(derived, want, "{name}: {role} solved to {derived:?}");
            }
        }
    }

    /// [`best_label`] satisfices: the first candidate that clears
    /// [`TEXT_FLOOR`] is the answer, even when a later one measures higher.
    #[test]
    fn a_label_is_the_first_candidate_that_clears() {
        let fill = Color::Rgb(255, 255, 255);
        let preferred = Color::Rgb(118, 118, 118);
        let starker = Color::Rgb(0, 0, 0);
        assert!(contrast(preferred, fill) >= TEXT_FLOOR);
        assert!(contrast(starker, fill) > contrast(preferred, fill));

        let label = best_label(fill, &[preferred, starker]);
        assert_eq!(
            label, preferred,
            "the starker candidate was taken over one that already cleared"
        );
    }

    /// A well at rest must read as a distinct region without competing with the
    /// screen behind it. `default_dark` — the reference the other presets are
    /// tuned against — sits at 1.20:1, and every rung above it spends contrast
    /// the text still needs, so the window is narrow on both sides: below 1.10
    /// the well disappears, above 1.35 it becomes a slab and the ladder on top
    /// of it runs out of room.
    fn check_well_window(theme: &Theme) {
        let ratio = contrast(theme.field, theme.background);
        assert!(
            (WELL_MIN..=WELL_MAX).contains(&ratio),
            "{} field is {ratio:.2}:1 on its background, outside the {WELL_MIN}..={WELL_MAX} window",
            theme.name
        );
    }

    /// A raised surface is read against a backdrop the modal layer has already
    /// blended toward `background`, so it has to differ from `background`
    /// itself — a dialog painted in the background color sinks into the very
    /// thing it floats over. It also has to stay *under* the well: a list
    /// declared inside a dialog is lifted out of the dialog exactly as it is
    /// lifted out of the screen, and a surface above the well would invert
    /// that and leave the list looking sunken into the dialog.
    fn check_surface_ordering(theme: &Theme) {
        // The two steps carry different floors because they are found
        // differently. A dialog has a ring frame around it, pinned at 3:1
        // above, so its fill only has to be a different color; a well has
        // no frame at all, so its fill is the whole separation.
        for (lower, upper, floor, pair) in [
            (
                theme.background,
                theme.surface,
                SURFACE_MIN,
                "surface over background",
            ),
            (theme.surface, theme.field, WELL_MIN, "well over surface"),
        ] {
            let ratio = contrast(lower, upper);
            assert!(
                ratio >= floor,
                "{}: {pair} is {ratio:.3}:1, below the {floor}:1 floor",
                theme.name
            );
            let lifted = luminance(upper) > luminance(lower);
            assert_eq!(
                lifted,
                luminance(theme.background) < 0.5,
                "{}: {pair} is lifted the wrong way",
                theme.name
            );
        }
    }

    /// The four rungs a well is painted from, in the order a list climbs them,
    /// taken from the component itself so the ladder under test is the one that
    /// actually gets painted.
    fn well_ladder(theme: &Theme) -> [(&'static str, Color); 4] {
        let style = ListStyle::from_theme(theme);
        [
            ("well at rest", style.background),
            ("focused well", style.focused_background),
            ("hovered well", style.hovered_background),
            ("cursor row", style.focused_row_background),
        ]
    }

    /// Each rung is a step further from the background, in whichever direction
    /// the background is not: a dark theme climbs toward white, a light one
    /// descends toward black. Steps below 1.05:1 are there in the numbers but
    /// not on the screen, which would leave focus or hover with no visible
    /// answer.
    fn check_well_ladder(theme: &Theme) {
        let light_theme = luminance(theme.background) > 0.5;
        let mut previous = ("background", theme.background);
        for (rung, color) in well_ladder(theme) {
            let climbs = luminance(color) > luminance(previous.1);
            assert_eq!(
                climbs, !light_theme,
                "{}: {rung} {color:?} moves the wrong way from {} {:?}",
                theme.name, previous.0, previous.1
            );
            let step = contrast(color, previous.1);
            assert!(
                step >= VISIBLE_STEP,
                "{}: {rung} is only {step:.3}:1 from {}, an invisible step",
                theme.name,
                previous.0
            );
            previous = (rung, color);
        }
    }

    /// Every foreground-on-fill pair a themed component paints as text, named by
    /// what a reader would call it — including the fills the components derive
    /// for focus and hover, which is where a label's contrast is spent, and
    /// which are taken from the real style constructors rather than recomputed.
    ///
    /// Disabled pairs are checked by `check_disabled`.
    /// WCAG 1.4.3 exempts inactive components, and a disabled control that met
    /// the text floor would not look disabled.
    fn text_pairs(theme: &Theme) -> Vec<(String, Color, Color)> {
        let mut pairs = surface_text_pairs(theme);
        pairs.append(&mut well_text_pairs(theme));
        pairs.append(&mut table_text_pairs(theme));
        pairs.append(&mut menu_text_pairs(theme));
        pairs.append(&mut control_text_pairs(theme));
        pairs
    }

    /// The pairs a menu paints under the cursor and on the open row it adds
    /// between the panel and the cursor. A destructive item takes these too:
    /// its own color marks it only at rest. Everything else a menu paints is
    /// the select's, pinned by `check_menu_tracks_the_select`.
    fn menu_text_pairs(theme: &Theme) -> Vec<(String, Color, Color)> {
        let menu = MenuStyle::from_theme(theme);
        vec![
            (
                "menu cursor row".to_owned(),
                menu.focused_option_foreground,
                menu.focused_option_background,
            ),
            (
                "menu open row".to_owned(),
                menu.focused_option_foreground,
                menu.open_option_background,
            ),
        ]
    }

    /// The pairs only a table paints: the rungs it adds between the hovered
    /// well and the cursor row, and the cursor's text on them. Everything else
    /// a table paints is the list's, pinned by `check_table_tracks_the_list`.
    fn table_text_pairs(theme: &Theme) -> Vec<(String, Color, Color)> {
        let table = TableStyle::from_theme(theme);
        vec![
            (
                "table cursor row band".to_owned(),
                table.focused_foreground,
                table.focused_band_background,
            ),
            (
                "table hovered heading".to_owned(),
                table.hovered_header_foreground,
                table.hovered_header_background,
            ),
            (
                "table selected cursor row".to_owned(),
                table.selected_focused_foreground,
                table.selected_focused_background,
            ),
        ]
    }

    /// The pairs painted straight onto a theme's own layers.
    fn surface_text_pairs(theme: &Theme) -> Vec<(String, Color, Color)> {
        let dialog = DialogStyle::from_theme(theme);
        let toast = ToasterStyle::from_theme(theme);
        vec![
            (
                "dialog description on its box".to_owned(),
                dialog.description_foreground,
                dialog.background,
            ),
            (
                "body text on background".to_owned(),
                theme.foreground,
                theme.background,
            ),
            (
                "muted text on background".to_owned(),
                theme.muted_foreground,
                theme.background,
            ),
            (
                "body text on surface".to_owned(),
                theme.foreground,
                theme.surface,
            ),
            (
                "muted text on surface".to_owned(),
                theme.muted_foreground,
                theme.surface,
            ),
            ("toast title".to_owned(), toast.foreground, toast.background),
            (
                "toast body".to_owned(),
                toast.muted_foreground,
                toast.background,
            ),
        ]
    }

    /// The pairs a list paints, over all four rungs of its well.
    fn well_text_pairs(theme: &Theme) -> Vec<(String, Color, Color)> {
        let style = ListStyle::from_theme(theme);
        let mut pairs = vec![
            (
                "cursor row text".to_owned(),
                style.focused_foreground,
                style.focused_row_background,
            ),
            (
                "selected cursor row text".to_owned(),
                style.selected_focused_foreground,
                style.selected_focused_background,
            ),
        ];
        // An invalid field keeps its error color whatever its interaction.
        let error = InputStyle::from_theme(theme).invalid_foreground;
        for (rung, fill) in &well_ladder(theme)[..3] {
            pairs.push((format!("error text on {rung}"), error, *fill));
        }
        let dialog = DialogStyle::from_theme(theme);
        let input = InputStyle::from_theme(theme);
        let checkbox = CheckboxStyle::from_theme(theme);
        for (pair, foreground, background) in [
            ("error title", error, theme.surface),
            ("dialog title", dialog.title_foreground, dialog.background),
            (
                "text under the caret",
                input.cursor_foreground,
                input.cursor_background,
            ),
            (
                "focused invalid checkbox",
                checkbox.focused_invalid_foreground,
                checkbox.focused_background,
            ),
            (
                "hovered invalid checkbox",
                checkbox.hovered_invalid_foreground,
                checkbox.hovered_background,
            ),
        ] {
            pairs.push((pair.to_owned(), foreground, background));
        }
        let menu = MenuStyle::from_theme(theme);
        pairs.push((
            "destructive menu item".to_owned(),
            menu.destructive,
            menu.panel_background,
        ));
        // Ordinary and selected rows both keep whichever backdrop the list
        // has, so each of the first three rungs carries two row colors.
        for (rung, fill) in &well_ladder(theme)[..3] {
            pairs.push((format!("list row on {rung}"), style.foreground, *fill));
            pairs.push((
                format!("selected row on {rung}"),
                style.selected_foreground,
                *fill,
            ));
        }
        pairs
    }

    /// The pairs a control paints, at rest and on the fills it derives for
    /// focus and hover.
    ///
    /// A button's label stays put while its fill shifts under focus and the
    /// pointer, so the fill is moving toward the label it has to stay legible
    /// against.
    fn control_text_pairs(theme: &Theme) -> Vec<(String, Color, Color)> {
        let tabs = TabsStyle::from_theme(theme);
        let mut pairs = Vec::new();
        for (variant, name) in [
            (ButtonVariant::Default, "default button"),
            (ButtonVariant::Secondary, "secondary button"),
            (ButtonVariant::Destructive, "destructive button"),
            (ButtonVariant::Ghost, "ghost button"),
            (ButtonVariant::Outline, "outline button"),
        ] {
            let button = ButtonStyle::from_theme(theme, variant);
            for (state, foreground, background) in [
                ("at rest", button.foreground, button.background),
                (
                    "focused",
                    button.focused_foreground,
                    button.focused_background,
                ),
                (
                    "hovered",
                    button.hovered_foreground,
                    button.hovered_background,
                ),
            ] {
                // A `Reset` fill shows whatever the button sits on, so the
                // label is measured against every backdrop it can land on.
                if background == Color::Reset {
                    for (place, backdrop) in
                        [("background", theme.background), ("surface", theme.surface)]
                    {
                        pairs.push((
                            format!("{name} label {state} on the {place}"),
                            foreground,
                            backdrop,
                        ));
                    }
                } else {
                    pairs.push((format!("{name} label {state}"), foreground, background));
                }
            }
        }
        for (label, foreground, background) in [
            (
                "selected tab",
                tabs.selected_foreground,
                tabs.selected_background,
            ),
            (
                "selected tab focused",
                tabs.selected_focused_foreground,
                tabs.selected_focused_background,
            ),
            (
                "selected tab hovered",
                tabs.selected_hovered_foreground,
                tabs.selected_hovered_background,
            ),
            ("tab", tabs.foreground, tabs.background),
            (
                "tab focused",
                tabs.focused_foreground,
                tabs.focused_background,
            ),
            (
                "tab hovered",
                tabs.hovered_foreground,
                tabs.hovered_background,
            ),
        ] {
            pairs.push((format!("{label} label"), foreground, background));
        }
        pairs
    }

    /// A toast's severity color is its frame and its one-character icon, not its
    /// text — the title and body are covered as text above. Both are graphical,
    /// so WCAG 1.4.11's 3:1 is the floor, measured on the surface the icon sits
    /// on.
    fn severity_accents(theme: &Theme) -> Vec<(&'static str, Color, Color)> {
        let toast = ToasterStyle::from_theme(theme);
        vec![
            ("success", toast.success, toast.background),
            ("info", toast.info, toast.background),
            ("warning", toast.warning, toast.background),
            ("loading", toast.loading, toast.background),
            ("error", toast.error, toast.background),
        ]
    }

    /// A fill that is also a severity color has to stay on the page while
    /// focused, not just at rest.
    ///
    /// Focus walks a fill toward the screen's own end, and on a light theme
    /// that is where the page already is — so a resting state that passes says
    /// nothing about the focused one. A hovered control has the pointer on it.
    ///
    /// Nord and Solarized are excused for the same reason they are excused
    /// elsewhere: their one red is mid-luminance and already misses at rest, so
    /// the states below it were never reachable.
    fn check_fill_states_stay_on_the_page(theme: &Theme) {
        if matches!(theme.name, "Nord" | "Solarized") {
            return;
        }
        let button = ButtonStyle::from_theme(theme, ButtonVariant::Destructive);
        let surface = ToasterStyle::from_theme(theme).background;
        for (state, fill) in [
            ("at rest", button.background),
            ("focused", button.focused_background),
        ] {
            let ratio = contrast(fill, surface);
            assert!(
                ratio >= LINE_FLOOR,
                "{}: the destructive fill {state} is {ratio:.2}:1 on a toast, below the \
                 {LINE_FLOOR}:1 floor",
                theme.name
            );
        }
    }

    /// Muted text has to be muted. It is the crate's most-painted color — every
    /// ordinary list row, every placeholder, every dialog description, every
    /// toast body — and if it lands on body text those roles stop being roles:
    /// a list's rows and its cursor row are then the same color, and the cursor
    /// row's whole emphasis is the fill under it.
    fn check_muted_recedes(theme: &Theme) {
        let step = contrast(theme.foreground, theme.muted_foreground);
        assert!(
            step >= MUTED_STEP,
            "{}: muted text is {step:.3}:1 from body text, below the {MUTED_STEP}:1 \
             that makes it a second register",
            theme.name
        );
        assert!(
            contrast(theme.muted_foreground, theme.background)
                < contrast(theme.foreground, theme.background),
            "{}: muted text is further from the background than body text",
            theme.name
        );
    }

    /// The three hued roles have to be three colors. A palette whose red slot
    /// holds a yellow repairs error and warning to the same tone otherwise, and
    /// an error that looks like a warning is worse than either being off-hue.
    fn check_accents_are_distinct(theme: &Theme) {
        for (left, right, pair) in [
            (theme.destructive, theme.warning, "destructive and warning"),
            (theme.destructive, theme.accent, "destructive and accent"),
            (theme.warning, theme.accent, "warning and accent"),
        ] {
            assert_ne!(left, right, "{}: {pair} are the same color", theme.name);
        }
    }

    /// A caret has to be findable on the screen it blinks on. Nothing paints it
    /// yet, which is exactly why it is measured: an unpainted role is the one
    /// that rots.
    fn check_cursor_is_visible(theme: &Theme) {
        let ratio = contrast(theme.cursor, theme.background);
        assert!(
            ratio >= LINE_FLOOR,
            "{}: the caret is {ratio:.2}:1 on the background, below the {LINE_FLOOR}:1 floor",
            theme.name
        );
    }

    /// A control's three fills, checked for size *and* direction.
    ///
    /// The sizes are a window: a step below it goes unnoticed, and one above it
    /// makes a control in this theme behave unlike the same control in another.
    /// Direction is the sign of two successive luminance steps agreeing:
    /// whichever way a theme's polarity sends a fill, it has to keep going that
    /// way.
    fn check_three_fills(theme: &Theme, role: &str, rest: Color, focused: Color, hovered: Color) {
        for (state, fill, target) in [
            ("focused", focused, FOCUS_STEP),
            ("hovered", hovered, HOVER_STEP),
        ] {
            let ratio = contrast(rest, fill);
            assert!(
                (target..target + 0.1).contains(&ratio),
                "{} {role}: {state} is {ratio:.3}:1 from rest, not {target}:1",
                theme.name
            );
        }
        let (first, second) = (
            luminance(focused) - luminance(rest),
            luminance(hovered) - luminance(focused),
        );
        assert!(
            first * second > 0.0,
            "{} {role}: focus moves {first:+.4} and hover {second:+.4}, so the states turn back \
             on themselves",
            theme.name
        );
    }

    fn check_control_fills(theme: &Theme) {
        for (role, variant) in [
            ("default button", ButtonVariant::Default),
            ("secondary button", ButtonVariant::Secondary),
            ("destructive button", ButtonVariant::Destructive),
        ] {
            let button = ButtonStyle::from_theme(theme, variant);
            check_three_fills(
                theme,
                role,
                button.background,
                button.focused_background,
                button.hovered_background,
            );
        }
        // An outline button has no fill, so its border has to do the telling.
        let outline = ButtonStyle::from_theme(theme, ButtonVariant::Outline);
        if let (Some(rest), Some(focused), Some(hovered)) = (
            outline.border,
            outline.focused_border,
            outline.hovered_border,
        ) {
            let room = contrast(rest, away_from(theme.background));
            let between = (LINE_HOVER_STEP / LINE_FOCUS_STEP).min(room.sqrt());
            for (moved, ratio, floor) in [
                (
                    "focused from rest",
                    contrast(focused, rest),
                    LINE_FOCUS_STEP.min(room / between),
                ),
                (
                    "hovered from rest",
                    contrast(hovered, rest),
                    LINE_HOVER_STEP.min(room),
                ),
                // Focus can overshoot by a channel, which counts near black.
                (
                    "hovered from focused",
                    contrast(hovered, focused),
                    between * 0.95,
                ),
            ] {
                assert!(
                    ratio >= floor - 1e-9,
                    "{} outline button: {moved} is {ratio:.3}:1, below {floor:.3}:1",
                    theme.name
                );
            }
            for backdrop in [theme.background, theme.surface] {
                for line in [focused, hovered] {
                    let ratio = contrast(line, backdrop);
                    assert!(
                        ratio >= LINE_FLOOR,
                        "{} outline button: an active border is {ratio:.3}:1",
                        theme.name
                    );
                }
            }
        }
        // Without a fill to compare at rest, a raised control is compared with
        // the quiet fill it raises to, and has to show on what is behind it.
        let ghost = ButtonStyle::from_theme(theme, ButtonVariant::Ghost);
        let checkbox = CheckboxStyle::from_theme(theme);
        for (role, focused, hovered) in [
            (
                "ghost button",
                ghost.focused_background,
                ghost.hovered_background,
            ),
            (
                "checkbox",
                checkbox.focused_background,
                checkbox.hovered_background,
            ),
        ] {
            check_three_fills(theme, role, theme.secondary, focused, hovered);
            for (layer, behind) in [("background", theme.background), ("surface", theme.surface)] {
                let ratio = contrast(focused, behind);
                assert!(
                    ratio >= FOCUS_STEP,
                    "{} {role}: focused is {ratio:.3}:1 on the {layer}",
                    theme.name
                );
            }
        }
        let tabs = TabsStyle::from_theme(theme);
        check_three_fills(
            theme,
            "selected tab",
            tabs.selected_background,
            tabs.selected_focused_background,
            tabs.selected_hovered_background,
        );
        check_three_fills(
            theme,
            "tab",
            tabs.background,
            tabs.focused_background,
            tabs.hovered_background,
        );
    }

    /// A select is a list wearing a trigger: the two derive the same well from
    /// the same theme, so the panel tracks the list it mirrors.
    fn check_select_tracks_the_list(theme: &Theme) {
        let list = ListStyle::from_theme(theme);
        let select = SelectStyle::from_theme(theme);
        for (role, left, right) in [
            ("well at rest", select.trigger_background, list.background),
            (
                "focused well",
                select.focused_trigger_background,
                list.focused_background,
            ),
            (
                "hovered well",
                select.hovered_trigger_background,
                list.hovered_background,
            ),
            (
                "cursor row",
                select.focused_option_background,
                list.focused_row_background,
            ),
            (
                "disabled well",
                select.disabled_background,
                list.disabled_background,
            ),
            (
                "disabled text",
                select.disabled_foreground,
                list.disabled_foreground,
            ),
        ] {
            assert_eq!(
                left, right,
                "{}: a select's {role} is not the list's",
                theme.name
            );
        }
    }

    /// A tree is a list whose rows fold: it paints every role the list does,
    /// so it inherits the list's contrast guarantees only while each matches.
    fn check_tree_tracks_the_list(theme: &Theme) {
        let list = ListStyle::from_theme(theme);
        let tree = TreeStyle::from_theme(theme);
        for (role, left, right) in [
            ("row text", tree.foreground, list.foreground),
            ("well at rest", tree.background, list.background),
            (
                "focused well",
                tree.focused_background,
                list.focused_background,
            ),
            (
                "hovered well",
                tree.hovered_background,
                list.hovered_background,
            ),
            (
                "selected text",
                tree.selected_foreground,
                list.selected_foreground,
            ),
            (
                "cursor text",
                tree.focused_foreground,
                list.focused_foreground,
            ),
            (
                "cursor row",
                tree.focused_row_background,
                list.focused_row_background,
            ),
            (
                "selected cursor text",
                tree.selected_focused_foreground,
                list.selected_focused_foreground,
            ),
            (
                "selected cursor row",
                tree.selected_focused_background,
                list.selected_focused_background,
            ),
            (
                "selected marker",
                tree.selected_marker,
                list.selected_marker,
            ),
            (
                "unselected marker",
                tree.unselected_marker,
                list.unselected_marker,
            ),
            (
                "disabled well",
                tree.disabled_background,
                list.disabled_background,
            ),
            (
                "disabled text",
                tree.disabled_foreground,
                list.disabled_foreground,
            ),
        ] {
            assert_eq!(
                left, right,
                "{}: a tree's {role} is not the list's",
                theme.name
            );
        }
    }

    /// An open menu beside an open select reads as one family: every role the
    /// two share is the same color.
    fn check_menu_tracks_the_select(theme: &Theme) {
        let select = SelectStyle::from_theme(theme);
        let menu = MenuStyle::from_theme(theme);
        for (role, left, right) in [
            (
                "trigger text",
                menu.trigger_foreground,
                select.value_foreground,
            ),
            (
                "well at rest",
                menu.trigger_background,
                select.trigger_background,
            ),
            (
                "focused well",
                menu.focused_trigger_background,
                select.focused_trigger_background,
            ),
            (
                "hovered well",
                menu.hovered_trigger_background,
                select.hovered_trigger_background,
            ),
            ("indicator", menu.indicator, select.indicator),
            ("border", menu.border, select.border),
            ("panel", menu.panel_background, select.panel_background),
            (
                "option text",
                menu.option_foreground,
                select.option_foreground,
            ),
            (
                "cursor text",
                menu.focused_option_foreground,
                select.focused_option_foreground,
            ),
            (
                "cursor row",
                menu.focused_option_background,
                select.focused_option_background,
            ),
            (
                "checked marker",
                menu.selected_marker,
                select.selected_marker,
            ),
            (
                "unchecked marker",
                menu.unselected_marker,
                select.unselected_marker,
            ),
            (
                "disabled well",
                menu.disabled_background,
                select.disabled_background,
            ),
            (
                "disabled text",
                menu.disabled_foreground,
                select.disabled_foreground,
            ),
        ] {
            assert_eq!(
                left, right,
                "{}: a menu's {role} is not the select's",
                theme.name
            );
        }
    }

    /// A palette's results are a list and its prompt is an input: every role
    /// it shares with either is the same color.
    fn check_palette_tracks_the_list(theme: &Theme) {
        let list = ListStyle::from_theme(theme);
        let input = InputStyle::from_theme(theme);
        let palette = CommandPaletteStyle::from_theme(theme);
        for (role, left, right) in [
            ("well at rest", palette.background, list.background),
            (
                "focused well",
                palette.focused_background,
                list.focused_background,
            ),
            (
                "hovered well",
                palette.hovered_background,
                list.hovered_background,
            ),
            (
                "cursor row",
                palette.focused_row_background,
                list.focused_row_background,
            ),
            (
                "disabled well",
                palette.disabled_background,
                list.disabled_background,
            ),
            (
                "disabled text",
                palette.disabled_foreground,
                list.disabled_foreground,
            ),
            ("border", palette.border, input.border),
            ("caret", palette.cursor_background, input.cursor_background),
            (
                "caret text",
                palette.cursor_foreground,
                input.cursor_foreground,
            ),
            (
                "selected text",
                palette.selection_foreground,
                input.selection_foreground,
            ),
            (
                "selection",
                palette.selection_background,
                input.selection_background,
            ),
        ] {
            assert_eq!(left, right, "{}: a palette's {role} differs", theme.name);
        }
    }

    /// A titled Select stands beside a titled Input in a form, so the two boxes
    /// match, and an error looks the same on every control that shows one.
    fn check_select_tracks_the_input(theme: &Theme) {
        let input = InputStyle::from_theme(theme);
        let select = SelectStyle::from_theme(theme);
        for (role, left, right) in [
            ("well", select.trigger_background, input.background),
            (
                "focused well",
                select.focused_trigger_background,
                input.focused_background,
            ),
            (
                "hovered well",
                select.hovered_trigger_background,
                input.hovered_background,
            ),
            ("value", select.value_foreground, input.foreground),
            (
                "placeholder",
                select.placeholder_foreground,
                input.placeholder_foreground,
            ),
            ("border", select.border, input.border),
            ("error", select.invalid_foreground, input.invalid_foreground),
            (
                "error on a checkbox",
                CheckboxStyle::from_theme(theme).invalid_foreground,
                input.invalid_foreground,
            ),
        ] {
            assert_eq!(left, right, "{}: a select's {role} differs", theme.name);
        }
        assert_eq!(select.trigger_border_style, input.border_style);
    }

    /// Disabled looks the same everywhere: text on the background, in a well or
    /// on a quiet fill fades like a disabled list row, and the fill like its
    /// well. A loud fill is the exception, a default or destructive button or
    /// the selected tab: it keeps its hue, and faded text would vanish on it.
    fn check_disabled_tracks_the_list(theme: &Theme) {
        let list = ListStyle::from_theme(theme);
        let input = InputStyle::from_theme(theme);
        let textarea = TextAreaStyle::from_theme(theme);
        let cycle = CycleStyle::from_theme(theme);
        let secondary = ButtonStyle::from_theme(theme, ButtonVariant::Secondary);
        let tabs = TabsStyle::from_theme(theme);
        for (control, text) in [
            ("secondary button", secondary.disabled_foreground),
            ("tab", tabs.disabled_foreground),
            ("input", input.disabled_foreground),
            ("text area", textarea.disabled_foreground),
            ("cycle", cycle.disabled_foreground),
            (
                "checkbox",
                CheckboxStyle::from_theme(theme).disabled_foreground,
            ),
            ("slider", SliderStyle::from_theme(theme).disabled_foreground),
            (
                "outline button",
                ButtonStyle::from_theme(theme, ButtonVariant::Outline).disabled_foreground,
            ),
            (
                "ghost button",
                ButtonStyle::from_theme(theme, ButtonVariant::Ghost).disabled_foreground,
            ),
        ] {
            assert_eq!(
                text, list.disabled_foreground,
                "{}: a disabled {control} is not a disabled list row",
                theme.name
            );
        }
        for (control, well) in [
            ("secondary button", secondary.disabled_background),
            ("tab", tabs.disabled_background),
            ("input", input.disabled_background),
            ("text area", textarea.disabled_background),
            ("cycle", cycle.disabled_background),
        ] {
            assert_eq!(
                well, list.disabled_background,
                "{}: a disabled {control} is not a disabled list's well",
                theme.name
            );
        }
    }

    /// A table beside a list reads as one family: every role the two share is
    /// the same color, and the table's own rungs sit visibly between the
    /// hovered well and the cursor row.
    fn check_table_tracks_the_list(theme: &Theme) {
        let list = ListStyle::from_theme(theme);
        let table = TableStyle::from_theme(theme);
        for (role, left, right) in [
            ("row text", table.foreground, list.foreground),
            ("well at rest", table.background, list.background),
            (
                "focused well",
                table.focused_background,
                list.focused_background,
            ),
            (
                "hovered well",
                table.hovered_background,
                list.hovered_background,
            ),
            (
                "selected text",
                table.selected_foreground,
                list.selected_foreground,
            ),
            (
                "cursor text",
                table.focused_foreground,
                list.focused_foreground,
            ),
            (
                "cursor row",
                table.focused_row_background,
                list.focused_row_background,
            ),
            ("heading text", table.header_foreground, list.foreground),
            ("footer text", table.footer_foreground, list.foreground),
            (
                "active heading text",
                table.active_header_foreground,
                list.selected_foreground,
            ),
            (
                "disabled well",
                table.disabled_background,
                list.disabled_background,
            ),
            (
                "disabled text",
                table.disabled_foreground,
                list.disabled_foreground,
            ),
        ] {
            assert_eq!(
                left, right,
                "{}: a table's {role} is not the list's",
                theme.name
            );
        }
        for (step, from, to) in [
            (
                "band over hovered well",
                list.hovered_background,
                table.focused_band_background,
            ),
            (
                "cursor cell over band",
                table.focused_band_background,
                table.focused_row_background,
            ),
            // With no marker, a selected cursor row is told apart by its fill.
            (
                "selected cursor over cursor",
                table.focused_row_background,
                table.selected_focused_background,
            ),
            (
                "selected cursor cell over band",
                table.focused_band_background,
                table.selected_focused_background,
            ),
        ] {
            let ratio = contrast(from, to);
            assert!(
                ratio >= VISIBLE_STEP,
                "{}: the table's {step} is {ratio:.3}:1, an invisible step",
                theme.name
            );
        }
        // The frozen-column rule is the theme's border, quieter than text but
        // still there on every row fill it crosses: the cursor row, a selected
        // cursor and a disabled row included. A disabled table draws it in its
        // disabled text instead, which the disabled checks cover.
        assert_eq!(table.divider_foreground, theme.border, "{}", theme.name);
        for (fill, backdrop) in [
            ("well at rest", table.background),
            ("focused well", table.focused_background),
            ("hovered well", table.hovered_background),
            ("cursor row band", table.focused_band_background),
            ("cursor row", table.focused_row_background),
            ("selected cursor", table.selected_focused_background),
            ("disabled row", table.disabled_background),
        ] {
            let ratio = contrast(table.divider_foreground, backdrop);
            assert!(
                ratio >= VISIBLE_STEP,
                "{}: the table's divider on the {fill} is {ratio:.3}:1, invisible",
                theme.name
            );
        }
    }

    fn check_severity_accents(theme: &Theme) {
        for (severity, accent, background) in severity_accents(theme) {
            let ratio = contrast(accent, background);
            assert!(
                ratio >= LINE_FLOOR,
                "{}: the {severity} accent is {ratio:.2}:1 on a toast, below the {LINE_FLOOR}:1 floor",
                theme.name
            );
        }
    }

    /// A disabled control has to look disabled, still be there, and still be
    /// read, on the screen and inside a dialog.
    ///
    /// Looking disabled needs both halves to move: a fill alone reads as
    /// "unfocused", and text alone leaves a well that still invites a click. The
    /// room between a field and the surface is small and the fill has to show
    /// against both, so each side gets about half of it. Disabled text is exempt
    /// from WCAG 1.4.3 and is supposed to recede, below enabled muted text; what
    /// it may not do is become hard to make out.
    fn check_disabled(theme: &Theme) {
        const HALF_A_WELL: f64 = 1.03;
        let list = ListStyle::from_theme(theme);
        for (beside, other) in [
            ("an enabled well", list.background),
            ("the surface", theme.surface),
            ("the background", theme.background),
        ] {
            let ratio = contrast(list.disabled_background, other);
            assert!(
                ratio >= HALF_A_WELL,
                "{}: a disabled well is {ratio:.3}:1 from {beside}",
                theme.name
            );
        }
        let recedes = contrast(list.foreground, list.disabled_foreground);
        assert!(
            recedes >= MUTED_STEP,
            "{}: disabled text is {recedes:.2}:1 from enabled muted text",
            theme.name
        );

        let default = ButtonStyle::from_theme(theme, ButtonVariant::Default);
        let destructive = ButtonStyle::from_theme(theme, ButtonVariant::Destructive);
        let tabs = TabsStyle::from_theme(theme);
        for (text, foreground, background) in [
            (
                "text in a well",
                list.disabled_foreground,
                list.disabled_background,
            ),
            (
                "text on the surface",
                list.disabled_foreground,
                theme.surface,
            ),
            (
                "text on the background",
                list.disabled_foreground,
                theme.background,
            ),
            (
                "default button",
                default.disabled_foreground,
                default.disabled_background,
            ),
            (
                "destructive button",
                destructive.disabled_foreground,
                destructive.disabled_background,
            ),
            (
                "selected tab",
                tabs.selected_disabled_foreground,
                tabs.selected_disabled_background,
            ),
        ] {
            let ratio = contrast(foreground, background);
            assert!(
                ratio >= DISABLED_FLOOR,
                "{}: disabled {text} is {ratio:.2}:1, below {DISABLED_FLOOR}:1",
                theme.name
            );
        }
        for (control, enabled, disabled) in [
            (
                "default button",
                default.background,
                default.disabled_background,
            ),
            (
                "destructive button",
                destructive.background,
                destructive.disabled_background,
            ),
        ] {
            assert!(
                contrast(disabled, theme.surface) < contrast(enabled, theme.surface),
                "{}: a disabled {control} is louder than an enabled one",
                theme.name
            );
        }
    }

    /// A theme may leave its surface to the terminal, and a disabled control
    /// still has to look disabled.
    #[test]
    fn disabled_differs_from_enabled_when_the_terminal_owns_the_surface() {
        let theme = Theme {
            surface: Color::Reset,
            ..Theme::default_dark()
        };
        let input = InputStyle::from_theme(&theme);
        assert_ne!(input.disabled_background, input.background);
        assert_ne!(input.disabled_foreground, input.placeholder_foreground);
        let button = ButtonStyle::from_theme(&theme, ButtonVariant::Default);
        assert_ne!(button.disabled_background, button.background);
    }

    /// A marker is a graphic, and it is what says a row is selected, so it holds
    /// the line floor on every fill it is painted on. On the cursor row it takes
    /// the color of the row's text, which is measured as text.
    fn check_selected_markers(theme: &Theme) {
        let marker = ListStyle::from_theme(theme).selected_marker;
        for (rung, fill) in &well_ladder(theme)[..3] {
            let ratio = contrast(marker, *fill);
            assert!(
                ratio >= LINE_FLOOR,
                "{}: a selected marker is {ratio:.2}:1 on {rung}",
                theme.name
            );
        }
    }

    /// A fill one tone off still reads as a fill; text one tone off is hard to
    /// read. The pairs are the ones [`text_pairs`] lists, including the ones off
    /// the background.
    fn check_text(theme: &Theme) {
        for (pair, foreground, background) in text_pairs(theme) {
            let ratio = contrast(foreground, background);
            assert!(
                ratio >= TEXT_FLOOR,
                "{}: {pair} is {ratio:.2}:1, below the {TEXT_FLOOR}:1 floor",
                theme.name
            );
        }
    }

    /// Without a theme the terminal's palette is unknown, so text on the
    /// terminal's own background has to be the terminal's own text: white
    /// vanishes on a light terminal and black on a dark one.
    #[test]
    fn fallback_text_off_a_fill_is_the_terminals_own() {
        let button = ButtonStyle::fallback();
        let cycle = CycleStyle::fallback();
        let list = ListStyle::fallback();
        let palette = CommandPaletteStyle::fallback();
        let menu = MenuStyle::fallback();
        let select = SelectStyle::fallback();
        let table = TableStyle::fallback();
        let tabs = TabsStyle::fallback();
        let tooltip = TooltipStyle::fallback();
        for (text, foreground, background) in [
            ("button", button.foreground, button.background),
            (
                "checkbox",
                CheckboxStyle::fallback().foreground,
                Color::Reset,
            ),
            ("cycle", cycle.foreground, cycle.background),
            ("list", list.foreground, list.background),
            ("table", table.foreground, table.background),
            ("prompt", palette.foreground, palette.background),
            ("command", palette.muted_foreground, palette.background),
            (
                "menu trigger",
                menu.trigger_foreground,
                menu.trigger_background,
            ),
            ("menu item", menu.option_foreground, menu.panel_background),
            (
                "select value",
                select.value_foreground,
                select.trigger_background,
            ),
            (
                "selected option",
                select.selected_foreground,
                select.panel_background,
            ),
            ("tooltip", tooltip.foreground, tooltip.background),
            (
                "selected tab, disabled",
                tabs.selected_disabled_foreground,
                tabs.selected_disabled_background,
            ),
        ] {
            assert_eq!(
                (foreground, background),
                (Color::Reset, Color::Reset),
                "{text} vanishes on some terminal"
            );
        }
    }

    /// How far apart two colors are in channels, from 0 to 441. Cyan and green
    /// differ by hue, which contrast does not see.
    fn distance(a: Color, b: Color) -> f64 {
        let channels = |color| resolve_rgb(color).expect("a painted color has channels");
        let ((r1, g1, b1), (r2, g2, b2)) = (channels(a), channels(b));
        [(r1, r2), (g1, g2), (b1, b2)]
            .map(|(one, other)| f64::from(one.abs_diff(other)).powi(2))
            .iter()
            .sum::<f64>()
            .sqrt()
    }

    /// Text on a fallback fill, measured in the colors real terminals paint.
    ///
    /// The floor is under [`LINE_FLOOR`] because the palette is the user's: a
    /// light theme's cyan against its own background is what it is. What the
    /// floor rules out is a pair no terminal gets right, such as anything on
    /// blue, and one that is a color on itself where bright colors are not.
    #[test]
    #[expect(clippy::too_many_lines, reason = "a table of pairs, checked one way")]
    fn fallback_fills_carry_their_text_and_differ_on_real_terminals() {
        const FLOOR: f64 = 2.5;
        let button = ButtonStyle::fallback();
        let chart = BarChartStyle::fallback();
        let checkbox = CheckboxStyle::fallback();
        let cycle = CycleStyle::fallback();
        let input = InputStyle::fallback();
        let list = ListStyle::fallback();
        let menu = MenuStyle::fallback();
        let palette = CommandPaletteStyle::fallback();
        let select = SelectStyle::fallback();
        let table = TableStyle::fallback();
        let tabs = TabsStyle::fallback();
        let textarea = TextAreaStyle::fallback();
        let toast = ToasterStyle::fallback();
        let tree = TreeStyle::fallback();
        let filled = [
            (
                "focused button",
                button.focused_foreground,
                button.focused_background,
            ),
            (
                "hovered button",
                button.hovered_foreground,
                button.hovered_background,
            ),
            (
                "focused checkbox",
                checkbox.focused_foreground,
                checkbox.focused_background,
            ),
            (
                "hovered checkbox",
                checkbox.hovered_foreground,
                checkbox.hovered_background,
            ),
            (
                "focused cycle",
                cycle.focused_foreground,
                cycle.focused_background,
            ),
            (
                "hovered cycle",
                cycle.hovered_foreground,
                cycle.hovered_background,
            ),
            (
                "input selection",
                input.selection_foreground,
                input.selection_background,
            ),
            (
                "text area selection",
                textarea.selection_foreground,
                textarea.selection_background,
            ),
            (
                "list cursor row",
                list.focused_foreground,
                list.focused_row_background,
            ),
            (
                "tree cursor row",
                tree.focused_foreground,
                tree.focused_row_background,
            ),
            (
                "highlighted command",
                palette.focused_row_foreground,
                palette.focused_row_background,
            ),
            (
                "focused menu trigger",
                menu.active_trigger_foreground,
                menu.focused_trigger_background,
            ),
            (
                "hovered menu trigger",
                menu.active_trigger_foreground,
                menu.hovered_trigger_background,
            ),
            (
                "hovered menu indicator",
                menu.active_indicator,
                menu.hovered_trigger_background,
            ),
            (
                "open menu item",
                menu.focused_option_foreground,
                menu.open_option_background,
            ),
            (
                "focused select value",
                select.active_value_foreground,
                select.focused_trigger_background,
            ),
            (
                "hovered select value",
                select.active_value_foreground,
                select.hovered_trigger_background,
            ),
            (
                "focused placeholder",
                select.active_placeholder_foreground,
                select.focused_trigger_background,
            ),
            (
                "focused invalid select",
                select.active_invalid_foreground,
                select.focused_trigger_background,
            ),
            (
                "table cursor row",
                table.focused_foreground,
                table.focused_row_background,
            ),
            (
                "selected table cursor row",
                table.selected_focused_foreground,
                table.selected_focused_background,
            ),
            (
                "hovered heading",
                table.hovered_header_foreground,
                table.hovered_header_background,
            ),
            ("value on a bar", chart.value_foreground, chart.bar),
            ("tab", tabs.foreground, tabs.background),
            (
                "focused tab",
                tabs.focused_foreground,
                tabs.focused_background,
            ),
            (
                "hovered tab",
                tabs.hovered_foreground,
                tabs.hovered_background,
            ),
            (
                "selected tab",
                tabs.selected_foreground,
                tabs.selected_background,
            ),
            ("toast", toast.foreground, toast.background),
            ("toast body", toast.muted_foreground, toast.background),
        ];
        for (terminal, background, foreground, palette) in desktop_terminals() {
            let painted = |color: Color, reset: Color| match color {
                Color::Reset => reset,
                named => {
                    let slot = vga_palette().iter().position(|entry| *entry == named);
                    palette[slot.expect("a fallback style uses named colors")]
                }
            };
            for (text, ink, fill) in filled {
                let ratio = contrast(painted(ink, foreground), painted(fill, background));
                assert!(
                    ratio >= FLOOR,
                    "{terminal}: {text} is {ink:?} on {fill:?}, {ratio:.2}:1"
                );
            }
            for (control, states) in [
                (
                    "button",
                    vec![
                        button.background,
                        button.focused_background,
                        button.hovered_background,
                    ],
                ),
                (
                    "select",
                    vec![
                        select.trigger_background,
                        select.focused_trigger_background,
                        select.hovered_trigger_background,
                    ],
                ),
                (
                    "menu",
                    vec![
                        menu.trigger_background,
                        menu.focused_trigger_background,
                        menu.hovered_trigger_background,
                    ],
                ),
                (
                    "tab",
                    vec![
                        tabs.background,
                        tabs.focused_background,
                        tabs.hovered_background,
                        tabs.selected_background,
                    ],
                ),
                (
                    "table row",
                    vec![
                        table.background,
                        table.focused_row_background,
                        table.selected_focused_background,
                    ],
                ),
            ] {
                for (index, state) in states.iter().enumerate() {
                    for other in &states[..index] {
                        let apart =
                            distance(painted(*state, background), painted(*other, background));
                        assert!(
                            apart >= 20.0,
                            "{terminal}: a {control} on {state:?} and on {other:?} look alike"
                        );
                    }
                }
            }
        }
    }

    /// The preset the contrast floors cannot reach, checked for the one thing
    /// they would have caught: a derived state that derives to nothing. Every
    /// state here is a blend, and a blend against [`Color::Reset`] returns its
    /// input, so each one has to be shown to have actually moved.
    #[test]
    fn terminal_theme_has_derived_component_surfaces() {
        let theme = Theme::terminal();
        let style = ListStyle::from_theme(&theme);

        assert_eq!(theme.background, Color::Reset);
        assert!(matches!(theme.surface, Color::Rgb(_, _, _)));
        assert!(matches!(theme.field, Color::Rgb(_, _, _)));
        assert_ne!(
            step(theme.field, away_from(theme.background), FIELD_FOCUS_STEP),
            theme.field
        );
        assert_ne!(
            style.disabled_background, style.background,
            "a disabled terminal well is the same fill as an enabled one"
        );
        assert_ne!(
            style.disabled_foreground, style.foreground,
            "disabled terminal rows are the same text color as enabled ones"
        );
    }

    /// A named accent survives only until something derives from it: focus
    /// resolves it through the VGA approximation, which replaces the terminal's
    /// own shade with a fixed one. A neutral primary makes that harmless — the
    /// derived states stay gray — so the preset's primary has to have no hue to
    /// lose.
    ///
    /// Being neutral is not enough on its own, which is why the second half is
    /// here: a list draws its selected marker in `primary` and its unselected
    /// one in `muted_foreground`, so the two neutrals the terminal palette
    /// offers cannot be the same one.
    #[test]
    fn terminal_primary_is_neutral_and_distinct_from_muted_text() {
        let theme = Theme::terminal();

        let pressed = nearest_to(theme.background);
        for color in [theme.primary, step(theme.primary, pressed, FOCUS_STEP)] {
            let (r, g, b) = resolve_rgb(color).expect("the terminal primary resolves to channels");
            assert!(
                r == g && g == b,
                "terminal primary derived {color:?}, which carries a hue",
            );
        }
        assert_ne!(
            theme.primary, theme.muted_foreground,
            "the terminal primary and its muted text are the same color, so a \
             selected marker cannot be told from an unselected one"
        );
    }

    /// `destructive` keeps a hue in this preset: the hue *is* the role, and a
    /// red button is red on every palette. Its derived fills resolve through
    /// the VGA table before they darken, so they land on fixed reds whatever red
    /// the terminal paints at rest. A label on a fixed fill has to be fixed too:
    /// the terminal's own black is its background, and light on a light theme.
    #[test]
    fn terminal_button_labels_are_as_fixed_as_the_fills_under_them() {
        let theme = Theme::terminal();
        for variant in [
            ButtonVariant::Default,
            ButtonVariant::Secondary,
            ButtonVariant::Destructive,
            ButtonVariant::Ghost,
        ] {
            let button = ButtonStyle::from_theme(&theme, variant);
            for (state, label, fill) in [
                (
                    "focused",
                    button.focused_foreground,
                    button.focused_background,
                ),
                (
                    "hovered",
                    button.hovered_foreground,
                    button.hovered_background,
                ),
            ] {
                assert!(
                    matches!((label, fill), (Color::Rgb(..), Color::Rgb(..))),
                    "{variant:?} {state}: {label:?} on {fill:?}"
                );
                let ratio = contrast(label, fill);
                assert!(ratio >= TEXT_FLOOR, "{variant:?} {state}: {ratio:.2}:1");
            }
        }
    }
}
