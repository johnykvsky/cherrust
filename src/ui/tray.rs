//! The icon in the system tray: a StatusNotifierItem, over D-Bus. Desktops
//! without such a tray do not show it.

use eframe::egui::Context;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::Receiver;

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub enum Command {
    Show,
    Quit,
}

/// The icon, which is removed on drop.
pub struct Tray {
    commands: Receiver<Command>,
    /// Whether something shows the icon.
    online: Arc<AtomicBool>,
    #[cfg(target_os = "linux")]
    handle: ksni::blocking::Handle<linux::Item>,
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

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use ksni::blocking::TrayMethods;
    use ksni::menu::{MenuItem, StandardItem};
    use std::sync::mpsc::{Sender, channel};

    /// Lives on the thread that talks to the tray.
    pub struct Item {
        title: String,
        commands: Sender<Command>,
        online: Arc<AtomicBool>,
        ctx: Context,
    }

    impl Item {
        fn send(&self, command: Command) {
            let _ = self.commands.send(command);
            // Wakes the app also while its window is hidden.
            self.ctx.request_repaint();
        }

        fn set_online(&self, online: bool) {
            self.online.store(online, Relaxed);
            self.ctx.request_repaint();
        }
    }

    impl Tray {
        pub fn new(ctx: &Context, title: &str) -> Result<Tray, ksni::Error> {
            let (sender, commands) = channel();
            let online = Arc::new(AtomicBool::new(true));
            let item = Item {
                title: title.into(),
                commands: sender,
                online: online.clone(),
                ctx: ctx.clone(),
            };
            Ok(Tray {
                commands,
                online,
                handle: item.spawn()?,
            })
        }

        /// Several windows have an icon each: the title tells them apart.
        pub fn set_title(&self, title: &str) {
            self.handle.update(|item| item.title = title.into());
        }
    }

    impl Drop for Tray {
        fn drop(&mut self) {
            self.handle.shutdown();
        }
    }

    /// The app icon as the tray wants it: ARGB.
    fn pixels() -> Option<ksni::Icon> {
        let icon = eframe::icon_data::from_png_bytes(crate::ui::ICON).ok()?;
        let mut data = icon.rgba;
        for pixel in data.as_chunks_mut::<4>().0 {
            pixel.rotate_right(1);
        }
        Some(ksni::Icon {
            width: icon.width as i32,
            height: icon.height as i32,
            data,
        })
    }

    impl ksni::Tray for Item {
        fn id(&self) -> String {
            "cherrust".into()
        }

        fn title(&self) -> String {
            self.title.clone()
        }

        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            pixels().into_iter().collect()
        }

        fn tool_tip(&self) -> ksni::ToolTip {
            ksni::ToolTip {
                title: self.title.clone(),
                ..Default::default()
            }
        }

        fn activate(&mut self, _: i32, _: i32) {
            self.send(Command::Show);
        }

        fn menu(&self) -> Vec<MenuItem<Item>> {
            [("Show", Command::Show), ("Quit", Command::Quit)]
                .into_iter()
                .map(|(label, command)| {
                    StandardItem {
                        label: label.into(),
                        activate: Box::new(move |item: &mut Item| item.send(command)),
                        ..Default::default()
                    }
                    .into()
                })
                .collect()
        }

        fn watcher_online(&self) {
            self.set_online(true);
        }

        fn watcher_offline(&self, _: ksni::OfflineReason) -> bool {
            self.set_online(false);
            // Wait for the tray to come back.
            true
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_icon_and_its_menu_send_commands() {
            let (sender, commands) = channel();
            let mut item = Item {
                title: "notes".into(),
                commands: sender,
                online: Arc::default(),
                ctx: Context::default(),
            };
            ksni::Tray::activate(&mut item, 0, 0);
            for entry in ksni::Tray::menu(&item) {
                if let MenuItem::Standard(entry) = entry {
                    (entry.activate)(&mut item);
                }
            }
            let sent: Vec<_> = commands.try_iter().collect();
            assert_eq!(sent, [Command::Show, Command::Show, Command::Quit]);
        }

        #[test]
        fn the_icon_has_all_its_pixels() {
            let icon = pixels().unwrap();
            assert_eq!(icon.data.len() as i32, icon.width * icon.height * 4);
        }
    }
}

#[cfg(not(target_os = "linux"))]
impl Tray {
    pub fn new(_: &Context, _: &str) -> Result<Tray, &'static str> {
        Err("only supported on Linux")
    }

    pub fn set_title(&self, _: &str) {}
}
