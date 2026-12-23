//! macOS and Linux (X11, or XWayland on Wayland, which does not let apps place their own windows).
//!
//! shortcut: the pet walks along the screen edge and does not hide for full-screen apps, because
//! winit exposes neither the Dock/panel nor that state; add native calls per OS if it gets in the way.

use crate::{brain::{Brain, Event}, sprite::{self, Pet}};
use softbuffer::{AlphaMode, Context, Pixel, Surface};
use std::{num::NonZeroU32, rc::Rc, time::{Duration, Instant}};
use winit::{
    application::ApplicationHandler,
    dpi::{PhysicalPosition, PhysicalSize},
    event::{ElementState, MouseButton, StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::{Window, WindowId, WindowLevel},
};

struct App {
    name: String,
    live: Option<Live>,
}

struct Live {
    window: Rc<Window>,
    surface: Surface<Rc<Window>, Rc<Window>>,
    pet: Pet,
    brain: Brain,
    /// Screen origin, width and bottom edge.
    screen: (f32, f32, f32),
    last_tick: Instant,
    shown: Option<(usize, usize)>,
}

pub fn run(names: &[String]) {
    let mut builder = EventLoop::builder();
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        builder.with_activation_policy(ActivationPolicy::Accessory); // no Dock icon
    }
    let event_loop = builder.build().expect("no display to walk on");
    event_loop.run_app(&mut App { name: names.first().cloned().unwrap_or_default(), live: None }).expect("event loop failed");
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.live.is_some() {
            return;
        }
        let monitor = el.primary_monitor().or_else(|| el.available_monitors().next()).expect("no monitor");
        let (at, size) = (monitor.position(), monitor.size());
        let screen = (at.x as f32, size.width as f32, at.y as f32 + size.height as f32);
        let scale = (monitor.scale_factor() * 2.0) as usize;
        let pet = match sprite::load(&self.name, scale) {
            Ok(pet) => pet,
            Err(_) => {
                eprintln!("No pets installed. Fetching Pikachu...");
                match crate::fetch::fetch("pikachu", None) {
                    Ok(name) => { self.name = name; }
                    Err(e) => { eprintln!("{e}\nRun: tagalong fetch pikachu"); std::process::exit(1); }
                }
                sprite::load(&self.name, scale).expect("just fetched")
            }
        };

        let attrs = Window::default_attributes()
            .with_title("tagalong")
            .with_inner_size(PhysicalSize::new(pet.w as u32, pet.h as u32))
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_active(false)
            .with_window_level(WindowLevel::AlwaysOnTop);
        #[cfg(target_os = "macos")]
        let attrs = winit::platform::macos::WindowAttributesExtMacOS::with_has_shadow(attrs, false);
        // A dock window is kept on top, off the task list, and never focused.
        #[cfg(target_os = "linux")]
        let attrs = winit::platform::x11::WindowAttributesExtX11::with_x11_window_type(
            attrs,
            vec![winit::platform::x11::WindowType::Dock],
        );
        let window = Rc::new(el.create_window(attrs).expect("could not create the pet's window"));
        let context = Context::new(window.clone()).expect("no drawing context");
        let surface = Surface::new(&context, window.clone()).expect("no drawing surface");
        let seed = std::time::UNIX_EPOCH.elapsed().map_or(1, |d| d.subsec_nanos());
        let brain = Brain::new(&self.name, seed, scale as f32, screen.1 - pet.w as f32, screen.2, pet.emotes.len());
        let mut live = Live { window, surface, pet, brain, screen, last_tick: Instant::now(), shown: None };
        live.fit();
        self.live = Some(live);
    }

    fn new_events(&mut self, el: &ActiveEventLoop, cause: StartCause) {
        if let (StartCause::ResumeTimeReached { .. }, Some(live)) = (cause, &mut self.live) {
            live.tick(el);
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(live) = &mut self.live else { return };
        match event {
            WindowEvent::RedrawRequested => {
                live.shown = None;
                live.tick(el);
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button, .. } => match button {
                MouseButton::Left => {
                    let _ = live.brain.poke();
                    live.tick(el);
                }
                MouseButton::Right => {
                    self.name = live.next_pet(&self.name);
                    sprite::save(std::slice::from_ref(&self.name));
                    live.tick(el);
                }
                MouseButton::Middle => {
                    live.brain.save();
                    el.exit();
                }
                _ => {}
            },
            WindowEvent::CloseRequested => {
                live.brain.save();
                el.exit();
            }
            _ => {}
        }
    }
}

impl Live {
    fn tick(&mut self, el: &ActiveEventLoop) {
        let (left, width, floor) = self.screen;
        let dt = self.last_tick.elapsed().as_millis() as u32;
        self.last_tick = Instant::now();
        let event = self.brain.step(dt, width - self.pet.w as f32, floor);
        match &event {
            // shortcut: evolving only happens on Windows; share its handle_event when this gets a menu.
            Event::LevelUp(level) | Event::Evolve { level, .. } => { self.brain.save(); eprintln!("Grew to Lv.{level}!"); }
            Event::None => {}
        }

        let (x, y) = (left + self.brain.x, self.brain.y - self.pet.h as f32);
        self.window.set_outer_position(PhysicalPosition::new(x as i32, y as i32));
        let frame = self.brain.frame(&self.pet);
        let pose_key = if self.brain.pose == crate::brain::Pose::Emote { 4 + self.brain.emote_idx() } else { self.brain.pose as usize };
        let now = (pose_key, frame);
        if self.shown != Some(now) {
            let px = self.brain.frame_pixels(&self.pet);
            match draw(&mut self.surface, self.pet.w, px) {
                Ok(()) => self.shown = Some(now),
                Err(e) => eprintln!("draw: {e}"),
            }
        }
        let wait = Duration::from_millis(self.brain.wait(&self.pet, floor).into());
        el.set_control_flow(ControlFlow::WaitUntil(Instant::now() + wait));
    }

    /// Match the window and its surface to the current pet.
    fn fit(&mut self) {
        let (w, h) = (self.pet.w as u32, self.pet.h as u32);
        let _ = self.window.request_inner_size(PhysicalSize::new(w, h));
        // X11 reports only `Ignored`, yet its compositor still reads the alpha byte we write.
        let mode = [AlphaMode::Premultiplied, AlphaMode::Postmultiplied, AlphaMode::Ignored]
            .into_iter()
            .find(|m| self.surface.supports_alpha_mode(*m))
            .unwrap_or_default();
        let (w, h) = (NonZeroU32::new(w).expect("pet has width"), NonZeroU32::new(h).expect("pet has height"));
        self.surface.configure(w, h, mode).expect("could not size the drawing surface");
        self.shown = None;
        self.window.request_redraw();
    }

    fn next_pet(&mut self, current: &str) -> String {
        let names = sprite::names();
        let at = names.iter().position(|n| n == current).map_or(0, |i| i + 1);
        for name in names.iter().cycle().skip(at).take(names.len()) {
            match sprite::load(name, self.brain.scale as usize) {
                Ok(pet) => {
                    self.pet = pet;
                    self.brain.set_name(name);
                    self.brain.set_emotes(self.pet.emotes.len());
                    self.fit();
                    return name.clone();
                }
                Err(e) => eprintln!("{e}"),
            }
        }
        current.to_owned()
    }
}

fn draw(surface: &mut Surface<Rc<Window>, Rc<Window>>, w: usize, px: &[u32]) -> Result<(), softbuffer::SoftBufferError> {
    let mut buffer = surface.next_buffer()?;
    for (x, y, out) in buffer.pixels_iter() {
        let p = px.get(y as usize * w + x as usize).copied().unwrap_or(0);
        *out = Pixel { r: (p >> 16) as u8, g: (p >> 8) as u8, b: p as u8, a: (p >> 24) as u8 };
    }
    buffer.present()
}
