//! A canvas under ordinary components: three animated scenes, drawn pixel by
//! pixel from app state, with a toolbar of real controls floating on top.
//!
//! - **Fireworks**: click anywhere to send a rocket there; Space fires a volley.
//! - **Plasma**: a shader that bends toward the pointer.
//! - **Fire**: drag across the canvas to set it alight.
//!
//! The canvas only paints and reports the pointer in pixels. Everything that
//! moves is app state, stepped on the clock in fixed ticks, and the scene is
//! drawn from it each frame — which is all an animation is here.

use std::{f64::consts::TAU, time::Duration};

use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Flex, Layout, Margin, Rect},
    style::{Color, Modifier, Style},
    text::Line,
    widgets::{Block, Clear, Paragraph},
};
use ratcn::{
    Button, Canvas, CanvasMarker, Cycle, Pixels, Theme,
    runtime::{
        Event, EventResult, FocusState, KeyCode, MouseButton, MouseKind, PointerShape, Ratcn,
    },
};

/// The scenes, in the order the toolbar cycles through them.
const SCENES: [&str; 3] = ["Fireworks", "Plasma", "Fire"];
const FIREWORKS: usize = 0;
const PLASMA: usize = 1;
const FIRE: usize = 2;
const HINTS: [&str; 3] = [
    "click to launch · space for a volley",
    "move the pointer to bend it",
    "drag to set it alight",
];

/// The simulation advances in fixed ticks, whatever the frame rate, so a slow
/// frame shows a later moment rather than a slower world.
const TICK: f64 = 1.0 / 60.0;
/// The most ticks one frame catches up on. A tab coming back from the
/// background should resume, not fast-forward through the minutes it missed.
const MAX_TICKS_PER_FRAME: u32 = 5;
/// Pull on a spark, in pixels per second per second.
const GRAVITY: f64 = 21.0;
/// Seconds of life left when a spark has cooled from white into its hue and
/// starts to fade.
const HOT: f64 = 1.2;

/// How the canvas packs pixels into cells. The world is simulated at the
/// size this gives, so try `CanvasMarker::Octant` for four times the pixels;
/// the scenes are measured in pixels, so they then look smaller.
const MARKER: CanvasMarker = CanvasMarker::HalfBlock;

type Rgb = (f64, f64, f64);

#[derive(Default)]
struct AppState {
    focus: FocusState,
    scene: usize,
    paused: bool,
    world: World,
}

/// What the app does with input: the canvas's pointer events arrive already
/// read as intents, in pixels.
#[derive(Clone)]
enum Msg {
    Focus(FocusState),
    Scene(usize),
    TogglePause,
    Hover(f64, f64),
    Burn(f64, f64),
    BurnEnd,
    Launch(f64, f64),
    Volley,
}

pub struct App {
    state: AppState,
    ratcn: Ratcn<AppState, Msg>,
    /// Clock time already simulated, so each frame runs only the ticks since.
    simulated: f64,
}

impl App {
    pub fn new() -> Self {
        Self {
            state: AppState::default(),
            ratcn: Ratcn::new().focus(|s: &AppState| &s.focus, Msg::Focus),
            simulated: demo_shared::monotonic_time().as_secs_f64(),
        }
    }

    fn update(&mut self, msg: Msg) {
        // Paused, the world takes no input: the scene holds still under the
        // pointer, and nothing queues up to happen on resume.
        let live = !self.state.paused;
        let world = &mut self.state.world;
        match msg {
            Msg::Focus(focus) => self.state.focus = focus,
            // A stroke's release lands on another scene's handler: end it here.
            Msg::Scene(scene) => {
                self.state.scene = scene;
                world.burning = false;
            }
            Msg::TogglePause => self.state.paused = !self.state.paused,
            Msg::Hover(x, y) if live => world.pointer = Some((x, y)),
            Msg::Burn(x, y) if live => {
                world.pointer = Some((x, y));
                world.burning = true;
            }
            Msg::BurnEnd => world.burning = false,
            Msg::Launch(x, y) if live => world.launch(x, y),
            Msg::Volley if live => {
                for _ in 0..5 {
                    world.launch_anywhere();
                }
            }
            Msg::Hover(..) | Msg::Burn(..) | Msg::Launch(..) | Msg::Volley => {}
        }
    }

    /// Run the ticks the clock says are due.
    fn advance(&mut self) {
        let now = demo_shared::monotonic_time().as_secs_f64();
        let backlog = f64::from(MAX_TICKS_PER_FRAME) * TICK;
        self.simulated = self.simulated.max(now - backlog);
        while self.simulated + TICK <= now {
            self.simulated += TICK;
            if !self.state.paused {
                self.state.world.step(self.state.scene);
            }
        }
    }
}

impl demo_shared::Demo for App {
    fn handle_event(&mut self, event: Event) -> bool {
        match self.ratcn.handle_event(event, &self.state) {
            EventResult::Emit(msg) => {
                self.update(msg);
                true
            }
            EventResult::Consumed => true,
            EventResult::Ignored => false,
        }
    }

    fn wake(&self) -> Option<Duration> {
        Some(demo_shared::ANIMATION_FRAME)
    }

    fn pointer_shape(&self) -> PointerShape {
        self.ratcn.pointer_shape()
    }

    fn draw(&mut self, buffer: &mut Buffer, area: Rect, theme: &Theme) {
        // The canvas covers the whole area, so the world simulates at the
        // size it will be shown.
        let Some((width, height)) = MARKER.pixel_size(area) else {
            return;
        };
        self.state.world.resize(width, height);
        self.advance();

        let state = &self.state;
        let scene = state.scene;
        self.ratcn.render_into(buffer, area, state, theme, |ctx| {
            let canvas = Canvas::new(|state: &AppState, pixels: &mut Pixels| {
                let world = &state.world;
                match state.scene {
                    FIREWORKS => world.draw_fireworks(pixels),
                    PLASMA => world.draw_plasma(pixels),
                    _ => world.draw_fire(pixels),
                }
            })
            .marker(MARKER)
            // The two ways a canvas hears the pointer.
            .on_mouse(move |mouse| {
                use MouseButton::Left;
                let (x, y) = (f64::from(mouse.x), f64::from(mouse.y));
                match (scene, mouse.kind) {
                    (_, MouseKind::Moved) => Some(Msg::Hover(x, y)),
                    // A stroke: answering the press captures the pointer, so
                    // the drag and its release report here, even off the
                    // canvas.
                    (FIRE, MouseKind::Down(Left) | MouseKind::Drag(Left)) => Some(Msg::Burn(x, y)),
                    (FIRE, MouseKind::Up(Left)) => Some(Msg::BurnEnd),
                    // A click: the press is left unanswered, so it also
                    // focuses the canvas for Space, and the runtime makes the
                    // click from the release.
                    (FIREWORKS, MouseKind::Click(Left)) => Some(Msg::Launch(x, y)),
                    _ => None,
                }
            })
            .on_key(move |key| {
                (scene == FIREWORKS && key.code == KeyCode::Char(' ')).then_some(Msg::Volley)
            });
            ctx.component("canvas", canvas, area);

            // Declared after the canvas, so it paints over the pixels.
            let picker = Cycle::new(SCENES).selection(|s: &AppState| s.scene, Msg::Scene);
            // The toolbar fits what it shows now: measured on the shown
            // option alone, the scene control is as wide as it paints.
            let scene_width = Cycle::<AppState, Msg>::new([SCENES[state.scene]]).width();
            let pause = Button::new(if state.paused { "Play" } else { "Pause" })
                .secondary()
                .on_press(|| Msg::TogglePause);
            let hint =
                Line::from(HINTS[state.scene]).style(Style::default().fg(theme.muted_foreground));
            let hint_width = u16::try_from(hint.width()).unwrap_or(u16::MAX);
            // One row of controls, padded into a bar set in from the corner.
            let row = Rect {
                height: 1,
                ..area.inner(Margin::new(4, 2))
            };
            let controls = [
                Constraint::Length(scene_width),
                Constraint::Length(pause.width()),
            ];
            // Whether the widest scene's controls and hint fit, so every scene
            // keeps the same layout at a given width.
            let widest_hint = HINTS.iter().map(|hint| Line::from(*hint).width()).max();
            let widest_hint = u16::try_from(widest_hint.unwrap_or(0)).unwrap_or(u16::MAX);
            let widest_pause = Button::<Msg>::new("Pause").width();
            let wide = [picker.width(), widest_pause, widest_hint, 4]
                .into_iter()
                .fold(0, u16::saturating_add)
                <= row.width;
            let (scene_area, pause_area, hint_area) = if wide {
                let [scene, pause, hint] = Layout::horizontal(
                    controls.into_iter().chain([Constraint::Length(hint_width)]),
                )
                .spacing(2)
                .areas(row);
                (scene, pause, Some(hint))
            } else {
                // Too narrow for the hint, as in a phone browser: the two
                // controls alone, centered across the canvas.
                let [scene, pause] = Layout::horizontal(controls)
                    .spacing(2)
                    .flex(Flex::Center)
                    .areas(Rect {
                        x: area.x,
                        width: area.width,
                        ..row
                    });
                (scene, pause, None)
            };
            let toolbar = scene_area
                .union(hint_area.unwrap_or(pause_area))
                .outer(Margin::new(2, 1))
                .intersection(area);

            // Clear, not just a background: a background alone would leave
            // the canvas's half-block glyphs showing through.
            ctx.paint_widget(Clear, toolbar);
            ctx.paint_widget(
                Block::new().style(Style::default().bg(theme.surface)),
                toolbar,
            );
            if let Some(hint_area) = hint_area {
                ctx.paint_widget(hint, hint_area);
            }
            ctx.component("scene", picker, scene_area);
            ctx.component("pause", pause, pause_area);

            // Paused, a plain box over the frozen scene: text and pixels on
            // one screen.
            if state.paused {
                // The word, a space either side, and the border.
                let card = area.centered(Constraint::Length(12), Constraint::Length(3));
                ctx.paint_widget(Clear, card);
                ctx.paint_widget(
                    Paragraph::new("PAUSED")
                        .centered()
                        .style(
                            Style::default()
                                .fg(theme.foreground)
                                .bg(theme.background)
                                .add_modifier(Modifier::BOLD),
                        )
                        .block(Block::bordered().border_style(Style::default().fg(theme.border))),
                    card,
                );
            }
        });
    }
}

struct Rocket {
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    /// Where it bursts; it climbs until it gets there.
    target_y: f64,
    hue: f64,
}

struct Spark {
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    /// Seconds left, counting down to nothing.
    life: f64,
    hue: f64,
}

/// Everything that moves, in pixel units, for whichever scene is showing.
struct World {
    width: u16,
    height: u16,
    time: f64,
    seed: u64,
    rockets: Vec<Rocket>,
    sparks: Vec<Spark>,
    next_launch: f64,
    /// Fire scene: heat per pixel, 0 to 1, row-major.
    heat: Vec<f64>,
    pointer: Option<(f64, f64)>,
    burning: bool,
}

impl Default for World {
    fn default() -> Self {
        Self {
            width: 0,
            height: 0,
            time: 0.0,
            seed: 0x9E37_79B9_7F4A_7C15,
            rockets: Vec::new(),
            sparks: Vec::new(),
            next_launch: 0.5,
            heat: Vec::new(),
            pointer: None,
            burning: false,
        }
    }
}

impl World {
    fn resize(&mut self, width: u16, height: u16) {
        if (width, height) != (self.width, self.height) {
            self.width = width;
            self.height = height;
            self.heat = vec![0.0; usize::from(width) * usize::from(height)];
        }
    }

    /// A number in `0.0..1.0`. Xorshift: plenty for sparks, and no dependency.
    fn random(&mut self) -> f64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        (self.seed >> 11) as f64 / (1u64 << 53) as f64
    }

    fn random_range(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.random()
    }

    /// Send a rocket up from the ground to burst at `(x, y)`.
    fn launch(&mut self, x: f64, y: f64) {
        let start_x = x + self.random_range(-8.0, 8.0);
        let ground = f64::from(self.height);
        let flight = self.random_range(0.9, 1.3);
        let hue = self.random();
        self.rockets.push(Rocket {
            x: start_x,
            y: ground,
            vx: (x - start_x) / flight,
            vy: (y - ground) / flight,
            target_y: y,
            hue,
        });
    }

    /// Send a rocket to burst somewhere in the upper sky.
    fn launch_anywhere(&mut self) {
        let x = self.random_range(0.1, 0.9) * f64::from(self.width);
        let y = self.random_range(0.1, 0.45) * f64::from(self.height);
        self.launch(x, y);
    }

    fn burst(&mut self, x: f64, y: f64, hue: f64) {
        let count = self.random_range(70.0, 120.0) as usize;
        let power = self.random_range(28.0, 46.0);
        for _ in 0..count {
            let angle = self.random() * TAU;
            // The square root spreads sparks evenly over the disc rather than
            // bunching them at the rim.
            let speed = power * self.random().sqrt();
            let life = self.random_range(0.9, 1.8);
            let hue = hue + self.random_range(-0.04, 0.04);
            self.sparks.push(Spark {
                x,
                y,
                vx: angle.cos() * speed,
                vy: angle.sin() * speed * 0.8,
                life,
                hue,
            });
        }
    }

    fn step(&mut self, scene: usize) {
        self.time += TICK;
        match scene {
            FIREWORKS => self.step_fireworks(),
            FIRE => self.step_fire(),
            _ => {}
        }
    }

    fn step_fireworks(&mut self) {
        if self.time >= self.next_launch {
            self.next_launch = self.time + self.random_range(0.6, 1.6);
            self.launch_anywhere();
        }
        let mut bursts = Vec::new();
        self.rockets.retain_mut(|rocket| {
            rocket.x += rocket.vx * TICK;
            rocket.y += rocket.vy * TICK;
            let arrived = rocket.y <= rocket.target_y;
            if arrived {
                bursts.push((rocket.x, rocket.y, rocket.hue));
            }
            !arrived
        });
        for (x, y, hue) in bursts {
            self.burst(x, y, hue);
        }
        for spark in &mut self.sparks {
            spark.vy += GRAVITY * TICK;
            // Air drag, so a burst blooms fast and then hangs.
            spark.vx *= 0.975;
            spark.vy *= 0.975;
            spark.x += spark.vx * TICK;
            spark.y += spark.vy * TICK;
            spark.life -= TICK;
        }
        self.sparks.retain(|spark| spark.life > 0.0);
    }

    /// The classic demoscene fire: the bottom row burns, and each pixel above
    /// takes the heat of one just below it, cooled a little and blown sideways.
    fn step_fire(&mut self) {
        let (width, height) = (usize::from(self.width), usize::from(self.height));
        if width == 0 || height < 2 {
            return;
        }
        for x in 0..width {
            self.heat[(height - 1) * width + x] = self.random_range(0.75, 1.0);
        }
        if self.burning
            && let Some((px, py)) = self.pointer
        {
            for _ in 0..40 {
                let x = px + self.random_range(-3.0, 3.0);
                let y = py + self.random_range(-3.0, 3.0);
                if x >= 0.0 && y >= 0.0 && (x as usize) < width && (y as usize) < height {
                    self.heat[y as usize * width + x as usize] = 1.0;
                }
            }
        }
        // The flames reach about two thirds of the way up, whatever the
        // canvas height.
        let cooling = 3.2 / height as f64;
        for y in 0..height - 1 {
            for x in 0..width {
                let below = self.heat[(y + 1) * width + x];
                let drift = (self.random() * 3.0) as usize;
                let to = (x + width + 1 - drift) % width;
                self.heat[y * width + to] = (below - self.random() * cooling).max(0.0);
            }
        }
    }

    fn draw_fireworks(&self, pixels: &mut Pixels) {
        let (width, height) = (i32::from(pixels.width()), i32::from(pixels.height()));
        // A night sky, darkest overhead, warming toward the horizon.
        for y in 0..height {
            let t = f64::from(y) / f64::from(height);
            let sky = lerp((5.0, 6.0, 20.0), (48.0, 22.0, 58.0), t * t);
            pixels.fill_rect(0, y, width, 1, rgb(sky));
        }
        // Stars, placed by hashing their index so they hold still, twinkling
        // out of phase.
        let (wide, high) = (u64::from(pixels.width()), u64::from(pixels.height()));
        for star in 0..wide * high / 140 {
            let spot = hash(star);
            let x = (spot % wide) as i32;
            let y = ((spot >> 32) % (high * 2 / 3).max(1)) as i32;
            let twinkle = 0.5 + 0.5 * (self.time * 2.0 + star as f64).sin();
            let level = 70.0 + 150.0 * twinkle;
            pixels.set(x, y, rgb((level, level, level * 1.1)));
        }
        // A skyline along the bottom, so the bursts have somewhere to be.
        let (mut x, mut building) = (0, 0);
        while x < width {
            building += 1;
            let shape = hash(building);
            let w = 4 + (shape % 9) as i32;
            let h = 4 + ((shape >> 8) % (high / 5).max(1)) as i32;
            pixels.fill_rect(x, height - h, w, h, Color::Rgb(8, 6, 14));
            // A lit window about one time in four.
            for wy in (height - h + 2..height - 1).step_by(3) {
                for wx in (x + 1..x + w - 1).step_by(2) {
                    let window = building << 32 | u64::from((wx + wy).unsigned_abs());
                    if hash(window).is_multiple_of(4) {
                        pixels.set(wx, wy, Color::Rgb(250, 200, 110));
                    }
                }
            }
            x += w + 1;
        }
        for rocket in &self.rockets {
            let (x, y) = (rocket.x as i32, rocket.y as i32);
            let tail_x = (rocket.x - rocket.vx * 0.06) as i32;
            let tail_y = (rocket.y - rocket.vy * 0.06) as i32;
            pixels.line(x, y, tail_x, tail_y, Color::Rgb(160, 120, 80));
            pixels.set(x, y, Color::Rgb(255, 240, 200));
        }
        for spark in &self.sparks {
            // Young sparks burn white-hot, then settle into their hue and fade.
            let fade = (spark.life / HOT).min(1.0);
            let heat = ((spark.life - HOT) * 2.0).clamp(0.0, 1.0);
            let (r, g, b) = lerp(hsv(spark.hue, 0.85, 1.0), (255.0, 255.0, 255.0), heat);
            let tail_x = (spark.x - spark.vx * 0.05) as i32;
            let tail_y = (spark.y - spark.vy * 0.05) as i32;
            let color = rgb((r * fade, g * fade, b * fade));
            pixels.line(tail_x, tail_y, spark.x as i32, spark.y as i32, color);
        }
    }

    fn draw_plasma(&self, pixels: &mut Pixels) {
        let t = self.time;
        let (width, height) = (pixels.width(), pixels.height());
        let (cx, cy) = self
            .pointer
            .unwrap_or((f64::from(width) / 2.0, f64::from(height) / 2.0));
        for y in 0..height {
            for x in 0..width {
                let (fx, fy) = (f64::from(x), f64::from(y));
                let distance = (fx - cx).hypot(fy - cy);
                let v = (fx * 0.055 + t).sin()
                    + (fy * 0.09 - t * 1.3).sin()
                    + ((fx + fy) * 0.035 + t * 0.7).sin()
                    + (distance * 0.16 - t * 2.4).sin();
                // A cosine palette: each channel a phase-shifted wave of v.
                let phase = v * 0.25 + t * 0.05;
                let channel = |offset: f64| 255.0 * (0.5 + 0.5 * (TAU * (phase + offset)).cos());
                let color = rgb((channel(0.0), channel(0.33), channel(0.67)));
                pixels.set(i32::from(x), i32::from(y), color);
            }
        }
    }

    fn draw_fire(&self, pixels: &mut Pixels) {
        let rows = self.heat.chunks(usize::from(self.width).max(1));
        for (y, row) in (0..).zip(rows) {
            for (x, &heat) in (0..).zip(row) {
                pixels.set(x, y, rgb(fire_color(heat)));
            }
        }
    }
}

/// Black through red, orange, and yellow to white.
fn fire_color(heat: f64) -> Rgb {
    const STOPS: [(f64, Rgb); 5] = [
        (0.0, (10.0, 4.0, 4.0)),
        (0.3, (140.0, 20.0, 8.0)),
        (0.55, (235.0, 90.0, 10.0)),
        (0.8, (255.0, 200.0, 50.0)),
        (1.0, (255.0, 255.0, 220.0)),
    ];
    let heat = heat.clamp(0.0, 1.0);
    let upper = STOPS
        .iter()
        .position(|&(at, _)| at >= heat)
        .unwrap_or(STOPS.len() - 1)
        .max(1);
    let ((a, from), (b, to)) = (STOPS[upper - 1], STOPS[upper]);
    lerp(from, to, (heat - a) / (b - a))
}

/// Splitmix64's finalizer: scatters consecutive numbers across all 64 bits,
/// so anything placed by index looks random and holds still.
fn hash(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn lerp(from: Rgb, to: Rgb, t: f64) -> Rgb {
    (
        from.0 + (to.0 - from.0) * t,
        from.1 + (to.1 - from.1) * t,
        from.2 + (to.2 - from.2) * t,
    )
}

fn hsv(hue: f64, saturation: f64, value: f64) -> Rgb {
    let channel = |n: f64| {
        let k = (n + hue.rem_euclid(1.0) * 6.0) % 6.0;
        255.0 * value * (1.0 - saturation * k.min(4.0 - k).clamp(0.0, 1.0))
    };
    (channel(5.0), channel(3.0), channel(1.0))
}

fn rgb((r, g, b): Rgb) -> Color {
    let channel = |v: f64| v.clamp(0.0, 255.0) as u8;
    Color::Rgb(channel(r), channel(g), channel(b))
}
