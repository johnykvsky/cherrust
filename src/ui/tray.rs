//! The icon in the system tray. Desktops without a tray do not show it.

use eframe::egui::Context;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::Receiver;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Show,
    Quit,
}

/// The icon, which is removed on drop.
pub struct Tray {
    commands: Receiver<Command>,
    /// Whether something shows the icon. False until the desktop has answered.
    online: Arc<AtomicBool>,
    icon: super::tray_icon::TrayIcon,
}

impl Tray {
    pub fn command(&self) -> Option<Command> {
        self.commands.try_recv().ok()
    }

    /// Without the icon there would be no way back to a hidden window.
    pub fn is_shown(&self) -> bool {
        self.online.load(Relaxed)
    }
}

mod linux {
    use super::*;
    use crate::ui::tray_icon::{Entry, Event, Look, Picture, TrayIcon};
    use std::sync::mpsc::{Sender, channel};

    impl Tray {
        /// Returns at once. The desktop is asked on a thread, as it can be slow.
        pub fn start(ctx: &Context, title: &str) -> Option<Tray> {
            let (sender, commands) = channel();
            let online = Arc::new(AtomicBool::new(false));
            let (shown, ctx) = (online.clone(), ctx.clone());
            let look = Look {
                id: "cherrust",
                title: title.into(),
                detail: String::new(),
                pictures: picture().into_iter().collect(),
                menu: vec![Entry::item("show", "Show"), Entry::item("quit", "Quit")],
            };
            let (icon, run) = TrayIcon::new(look, move |event| {
                tell(event, &shown, &sender);
                // Wakes the app also while its window is hidden.
                ctx.request_repaint();
            });
            std::thread::spawn(move || {
                if let Err(e) = zbus::block_on(run) {
                    eprintln!("cannot use the system tray: {e}");
                }
            });
            Some(Tray {
                commands,
                online,
                icon,
            })
        }

        /// Several windows have an icon each: the title tells them apart.
        pub fn set_title(&self, title: &str) {
            self.icon.set_title(title);
        }
    }

    fn tell(event: Event, online: &AtomicBool, commands: &Sender<Command>) {
        let command = match event {
            Event::Online(shown) => return online.store(shown, Relaxed),
            Event::Click | Event::Menu("show") => Command::Show,
            Event::Menu("quit") => Command::Quit,
            _ => return,
        };
        let _ = commands.send(command);
    }

    fn picture() -> Option<Picture> {
        let icon = eframe::icon_data::from_png_bytes(crate::ui::ICON).ok()?;
        Some(Picture::from_rgba(icon.width as usize, icon.rgba))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_icon_and_its_menu_send_commands() {
            let (sender, commands) = channel();
            let online = AtomicBool::new(false);
            for event in [
                Event::Online(true),
                Event::Click,
                Event::MiddleClick,
                Event::Menu("show"),
                Event::Menu("quit"),
            ] {
                tell(event, &online, &sender);
            }
            assert!(online.load(Relaxed));
            let sent: Vec<_> = commands.try_iter().collect();
            assert_eq!(sent, [Command::Show, Command::Show, Command::Quit]);
        }

        #[test]
        fn the_icon_has_all_its_pixels() {
            let picture = picture().unwrap();
            assert_eq!(picture.argb.len(), picture.size * picture.size * 4);
        }
    }
}
