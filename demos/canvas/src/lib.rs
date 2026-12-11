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
    layout::{Margin, Rect},
    style::{Color, Style},
    text::Line,
    widgets::{Clear, Widget},
};
use ratcn::{
    Button, Canvas, CanvasMouse, Cycle, Pixels, Theme,
    runtime::{
        Event, EventResult, FocusState, KeyCode, MouseButton, MouseKind, PointerShape, Ratcn,
    },
};

const SCENES: [&str; 3] = ["Fireworks", "Plasma", "Fire"];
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
const GRAVITY: f64 = 60.0;

#[derive(Default)]
struct AppState {
    focus: FocusState,
    scene: usize,
    paused: bool,
    world: World,
}

#[derive(Clone)]
enum Msg {
    Focus(FocusState),
    Scene(usize),
    TogglePause,
    Pointer(CanvasMouse),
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
        let world = &mut self.state.world;
        match msg {
            Msg::Focus(focus) => self.state.focus = focus,
            Msg::Scene(scene) => self.state.scene = scene,
            Msg::TogglePause => self.state.paused = !self.state.paused,
            Msg::Volley => {
                for _ in 0..5 {
                    let x = world.random_range(0.15, 0.85) * f64::from(world.width);
                    let y = world.random_range(0.1, 0.45) * f64::from(world.height);
                    world.launch(x, y);
                }
            }
            Msg::Pointer(mouse) => {
                let at = (f64::from(mouse.x), f64::from(mouse.y));
                match mouse.kind {
                    // Motion with no button held also ends a burn whose
                    // release landed off the canvas, where it never saw it.
                    MouseKind::Moved => {
                        world.pointer = Some(at);
                        world.pressing = false;
                    }
                    MouseKind::Drag(MouseButton::Left) => {
                        world.pointer = Some(at);
                        world.pressing = true;
                    }
                    MouseKind::Up(_) => world.pressing = false,
                    MouseKind::Click(MouseButton::Left) => world.launch(at.0, at.1),
                    _ => {}
                }
            }
        }
    }

    /// Run the ticks the clock says are due.
    fn advance(&mut self) {
        let now = demo_shared::monotonic_time().as_secs_f64();
        let mut ticks = 0;
        while self.simulated + TICK <= now {
            self.simulated += TICK;
            ticks += 1;
            if ticks > MAX_TICKS_PER_FRAME {
                self.simulated = now;
                break;
            }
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
        // The canvas covers the whole area, so its grid is known before
        // rendering, and the world simulates at the size it will be shown.
        let grid = Pixels::for_area(area);
        self.state.world.resize(grid.width(), grid.height());
        self.advance();

        let state = &self.state;
        self.ratcn.render_into(buffer, area, state, theme, |ctx| {
            let canvas = Canvas::new(|state: &AppState, pixels: &mut Pixels| match state.scene {
                0 => state.world.draw_fireworks(pixels),
                1 => state.world.draw_plasma(pixels),
                _ => state.world.draw_fire(pixels),
            })
            // A press is left unanswered, so it focuses the canvas for Space.
            .on_mouse(|mouse| {
                (!matches!(mouse.kind, MouseKind::Down(_))).then_some(Msg::Pointer(mouse))
            })
            .on_key(|key| (key.code == KeyCode::Char(' ')).then_some(Msg::Volley));
            ctx.component("canvas", canvas, area);

            // Declared after the canvas, so it paints over the pixels.
            let scene = Cycle::new(SCENES).selection(|s: &AppState| s.scene, Msg::Scene);
            let pause = Button::new(if state.paused { "Play" } else { "Pause" })
                .secondary()
                .on_press(|| Msg::TogglePause);
            let hint = HINTS[state.scene];
            // Sized for the longest hint, so the toolbar holds still as the
            // scene changes.
            let longest_hint = HINTS
                .iter()
                .map(|hint| hint.chars().count())
                .max()
                .unwrap_or(0);
            let inner_width = scene.width() + 1 + pause.width() + 2 + longest_hint as u16;
            let toolbar = Rect::new(area.x + 2, area.y + 1, inner_width + 4, 3).intersection(area);
            let inner = toolbar.inner(Margin::new(2, 1));
            let scene_area = Rect {
                width: scene.width(),
                height: 1,
                ..inner
            };
            let pause_area = Rect {
                x: scene_area.right() + 1,
                width: pause.width(),
                height: 1,
                ..inner
            };
            let hint_area = Rect {
                x: pause_area.right() + 2,
                width: inner.right().saturating_sub(pause_area.right() + 2),
                height: 1,
                ..inner
            };
            ctx.paint(move |ctx| {
                let (surface, muted) = (ctx.theme.surface, ctx.theme.muted_foreground);
                ctx.with_buffer(toolbar, |area, buf| {
                    // Clear, not just a background: a background alone would
                    // leave the canvas's half-block glyphs showing through.
                    Clear.render(area, buf);
                    buf.set_style(area, Style::default().bg(surface));
                    Line::from(hint)
                        .style(Style::default().fg(muted))
                        .render(hint_area, buf);
                });
            });
            ctx.component("scene", scene, scene_area);
            ctx.component("pause", pause, pause_area);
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
    pressing: bool,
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
            pressing: false,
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

    fn burst(&mut self, x: f64, y: f64, hue: f64) {
        let count = 70 + (self.random() * 50.0) as usize;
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
            0 => self.step_fireworks(),
            2 => self.step_fire(),
            _ => {}
        }
    }

    fn step_fireworks(&mut self) {
        if self.time >= self.next_launch {
            self.next_launch = self.time + self.random_range(0.6, 1.6);
            let x = self.random_range(0.1, 0.9) * f64::from(self.width);
            let y = self.random_range(0.12, 0.4) * f64::from(self.height);
            self.launch(x, y);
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
            spark.vy += GRAVITY * 0.35 * TICK;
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
            let flicker = self.random_range(0.75, 1.0);
            self.heat[(height - 1) * width + x] = flicker;
        }
        if self.pressing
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
        // The flames should reach about two thirds of the way up, whatever
        // the canvas height.
        let cooling = 1.6 / height as f64;
        for y in 0..height - 1 {
            for x in 0..width {
                let below = self.heat[(y + 1) * width + x];
                let drift = (self.random() * 3.0) as usize;
                let to = (x + width + 1 - drift) % width;
                let cooled = below - self.random() * cooling * 2.0;
                self.heat[y * width + to] = cooled.max(0.0);
            }
        }
    }

    fn draw_fireworks(&self, pixels: &mut Pixels) {
        let (width, height) = (i32::from(pixels.width()), i32::from(pixels.height()));
        // A night sky, darkest overhead, warming toward the horizon.
        for y in 0..height {
            let t = f64::from(y) / f64::from(height.max(1));
            let sky = mix((5.0, 6.0, 20.0), (48.0, 22.0, 58.0), t * t);
            for x in 0..width {
                pixels.set(x, y, rgb(sky));
            }
        }
        // Stars, placed by hashing their index so they hold still, twinkling
        // out of phase.
        for star in 0..(width * height / 140) {
            let hash = mix_bits(star as u64);
            let x = (hash % width.max(1) as u64) as i32;
            let y = ((hash >> 32) % (height.max(1) as u64 * 2 / 3).max(1)) as i32;
            let twinkle = 0.5 + 0.5 * (self.time * 2.0 + star as f64).sin();
            let level = 70.0 + 150.0 * twinkle;
            pixels.set(x, y, rgb((level, level, level * 1.1)));
        }
        // A skyline along the bottom, so the bursts have somewhere to be.
        let mut x = 0;
        let mut building = 0u64;
        while x < width {
            building += 1;
            let hash = building.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 24;
            let w = 4 + (hash % 9) as i32;
            let h = 4 + ((hash >> 8) % (height as u64 / 5).max(1)) as i32;
            pixels.fill_rect(x, height - h, w, h, Color::Rgb(8, 6, 14));
            // A few lit windows.
            for wy in (height - h + 2..height - 1).step_by(3) {
                for wx in (x + 1..x + w - 1).step_by(2) {
                    if (hash >> ((wx + wy) % 30)) & 3 == 0 {
                        pixels.set(wx, wy, Color::Rgb(250, 200, 110));
                    }
                }
            }
            x += w + 1;
        }
        for rocket in &self.rockets {
            let (x, y) = (rocket.x as i32, rocket.y as i32);
            pixels.line(
                x,
                y,
                (rocket.x - rocket.vx * 0.06) as i32,
                (rocket.y - rocket.vy * 0.06) as i32,
                Color::Rgb(160, 120, 80),
            );
            pixels.set(x, y, Color::Rgb(255, 240, 200));
        }
        for spark in &self.sparks {
            let fade = (spark.life / 1.2).min(1.0);
            // Young sparks burn white-hot, then settle into their hue and fade.
            let heat = ((spark.life - 1.2) * 2.0).clamp(0.0, 1.0);
            let color = mix(hsv(spark.hue, 0.85, 1.0), (255.0, 255.0, 255.0), heat);
            let color = (color.0 * fade, color.1 * fade, color.2 * fade);
            let trail = (spark.x - spark.vx * 0.05, spark.y - spark.vy * 0.05);
            pixels.line(
                trail.0 as i32,
                trail.1 as i32,
                spark.x as i32,
                spark.y as i32,
                rgb(color),
            );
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
                let distance = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
                let v = (fx * 0.055 + t).sin()
                    + (fy * 0.09 - t * 1.3).sin()
                    + ((fx + fy) * 0.035 + t * 0.7).sin()
                    + (distance * 0.16 - t * 2.4).sin();
                // A cosine palette: each channel a phase-shifted wave of v.
                let phase = v * 0.25 + t * 0.05;
                let channel = |offset: f64| 255.0 * (0.5 + 0.5 * (TAU * (phase + offset)).cos());
                pixels.set(
                    i32::from(x),
                    i32::from(y),
                    rgb((channel(0.0), channel(0.33), channel(0.67))),
                );
            }
        }
    }

    fn draw_fire(&self, pixels: &mut Pixels) {
        let width = usize::from(self.width);
        pixels.fill(Color::Rgb(10, 4, 4));
        for (index, &heat) in self.heat.iter().enumerate() {
            if heat > 0.02 {
                let (x, y) = (index % width, index / width);
                pixels.set(x as i32, y as i32, rgb(fire(heat)));
            }
        }
    }
}

/// Black through red, orange, and yellow to white.
fn fire(heat: f64) -> (f64, f64, f64) {
    const STOPS: [(f64, (f64, f64, f64)); 5] = [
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
    mix(from, to, (heat - a) / (b - a))
}

/// Splitmix64's finalizer: scatters consecutive numbers across all 64 bits.
fn mix_bits(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn mix(from: (f64, f64, f64), to: (f64, f64, f64), t: f64) -> (f64, f64, f64) {
    (
        from.0 + (to.0 - from.0) * t,
        from.1 + (to.1 - from.1) * t,
        from.2 + (to.2 - from.2) * t,
    )
}

fn hsv(hue: f64, saturation: f64, value: f64) -> (f64, f64, f64) {
    let channel = |n: f64| {
        let k = (n + hue.rem_euclid(1.0) * 6.0) % 6.0;
        value * (1.0 - saturation * k.min(4.0 - k).clamp(0.0, 1.0))
    };
    (
        channel(5.0) * 255.0,
        channel(3.0) * 255.0,
        channel(1.0) * 255.0,
    )
}

fn rgb((r, g, b): (f64, f64, f64)) -> Color {
    let channel = |v: f64| v.clamp(0.0, 255.0) as u8;
    Color::Rgb(channel(r), channel(g), channel(b))
}
