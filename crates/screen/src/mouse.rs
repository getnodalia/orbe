// SPDX-License-Identifier: MIT
//! Gives the window's pointer the shape a game asks for, and holds it when the game wants it to.

use egui::viewport::{CursorGrab, ViewportCommand};
use egui::{Context, CursorIcon};
use orbe_input::MouseMode;
use orbe_math::Vec2;

/// What the window's pointer was told last.
#[derive(Debug, Default)]
pub struct Mouse {
    held: MouseMode,
}

impl Mouse {
    /// Shows the pointer as the game asks: `cursor` is its shape as the web names it, and `over`
    /// says whether it is over the game. A window that is not the one in use, and one whose game
    /// does not have the mouse (`has` is false), lets the pointer go.
    pub fn show(&mut self, ctx: &Context, mode: MouseMode, cursor: &str, over: bool, has: bool) {
        let mine = has && ctx.input(|i| i.focused);
        let to = if mine { mode } else { MouseMode::Visible };
        if (to.is_held() || self.held.is_held()) && self.held != to {
            for grab in grabs(to) {
                ctx.send_viewport_cmd(ViewportCommand::CursorGrab(*grab));
            }
        }
        self.held = to;
        if to.is_unseen() && (over || to.is_held()) {
            ctx.set_cursor_icon(CursorIcon::None);
        } else if over && cursor != "default" {
            ctx.set_cursor_icon(shape(cursor));
        }
    }

    /// Lets the pointer go, as when the game ends.
    pub fn release(&mut self, ctx: &Context) {
        self.show(ctx, MouseMode::Visible, "default", false, false);
    }

    /// Whether the pointer is held in its place, and only how far the mouse goes counts.
    pub fn is_captured(&self) -> bool {
        self.held == MouseMode::Captured
    }

    /// How far the mouse went since the last frame, as the device says.
    pub fn moved(&self, ctx: &Context) -> Vec2 {
        let sum = ctx.input(|i| {
            let steps = i.events.iter().filter_map(|e| match e {
                egui::Event::MouseMoved(by) => Some(Vec2::new(by.x, by.y)),
                _ => None,
            });
            steps.fold(Vec2::ZERO, |sum, by| Vec2::new(sum.x + by.x, sum.y + by.y))
        });
        if hears_twice() {
            return Vec2::new(sum.x / 2.0, sum.y / 2.0);
        }
        sum
    }
}

/// Whether each step of the mouse comes twice while the pointer is held. An X server tells the
/// program that holds the pointer once for the hold and once for having asked to hear the mouse.
fn hears_twice() -> bool {
    let x11 = cfg!(all(unix, not(target_os = "macos")));
    let set = |name| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    x11 && !set("WAYLAND_DISPLAY") && !set("WAYLAND_SOCKET")
}

/// How to hold the pointer. Not every system can keep it still: where it cannot, keeping it in the
/// window does as well, and what comes second replaces what came first where both can.
fn grabs(mode: MouseMode) -> &'static [CursorGrab] {
    match mode {
        MouseMode::Visible | MouseMode::Hidden => &[CursorGrab::None],
        MouseMode::Confined => &[CursorGrab::Confined],
        MouseMode::Captured if cfg!(target_os = "macos") => &[CursorGrab::Locked],
        MouseMode::Captured => &[CursorGrab::Confined, CursorGrab::Locked],
    }
}

fn shape(name: &str) -> CursorIcon {
    match name {
        "text" => CursorIcon::Text,
        "pointer" => CursorIcon::PointingHand,
        "crosshair" => CursorIcon::Crosshair,
        "wait" => CursorIcon::Wait,
        "progress" => CursorIcon::Progress,
        "grab" => CursorIcon::Grab,
        "copy" => CursorIcon::Copy,
        "not-allowed" => CursorIcon::NotAllowed,
        "ns-resize" => CursorIcon::ResizeVertical,
        "ew-resize" => CursorIcon::ResizeHorizontal,
        "nesw-resize" => CursorIcon::ResizeNeSw,
        "nwse-resize" => CursorIcon::ResizeNwSe,
        "move" => CursorIcon::Move,
        "row-resize" => CursorIcon::ResizeRow,
        "col-resize" => CursorIcon::ResizeColumn,
        "help" => CursorIcon::Help,
        _ => CursorIcon::Default,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(
        ctx: &Context,
        focused: bool,
        mut run: impl FnMut(&Context),
    ) -> (CursorIcon, Vec<CursorGrab>) {
        let input = egui::RawInput {
            focused,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| run(ui.ctx()));
        out.textures_delta.clear();
        let commands = out.viewport_output.values().flat_map(|v| &v.commands);
        let grabs = commands.filter_map(|c| match c {
            ViewportCommand::CursorGrab(g) => Some(*g),
            _ => None,
        });
        (out.platform_output.cursor_icon, grabs.collect())
    }

    #[test]
    fn the_pointer_is_held_once_and_let_go_when_the_window_is_left() {
        let ctx = Context::default();
        let mut mouse = Mouse::default();
        let mut go = |focused, mode, cursor: &str| {
            frame(&ctx, focused, |c| mouse.show(c, mode, cursor, true, true))
        };
        let (icon, grabs) = go(true, MouseMode::Visible, "crosshair");
        assert_eq!((icon, grabs.len()), (CursorIcon::Crosshair, 0));
        let (icon, grabs) = go(true, MouseMode::Captured, "default");
        assert_eq!(icon, CursorIcon::None);
        assert_eq!(grabs.last(), Some(&CursorGrab::Locked));
        assert!(go(true, MouseMode::Captured, "default").1.is_empty());
        let (icon, grabs) = go(false, MouseMode::Captured, "default");
        assert_eq!((icon, grabs), (CursorIcon::Default, vec![CursorGrab::None]));
        let (icon, grabs) = go(true, MouseMode::Hidden, "default");
        assert_eq!((icon, grabs.len()), (CursorIcon::None, 0));
    }
}
