//! System tray icon and menu.

use std::sync::mpsc::{channel, Receiver};

use eframe::egui;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::i18n::Tr;
use crate::widgets::icon_rgba;

pub enum TrayAction {
    Show,
    Toggle,
    Quit,
}

pub struct Tray {
    icon: TrayIcon,
    open: MenuItem,
    toggle: CheckMenuItem,
    quit: MenuItem,
    rx: Receiver<TrayAction>,
    shown_on: Option<bool>,
}

fn make_icon(on: bool) -> Option<Icon> {
    let (rgba, size) = icon_rgba(on);
    Icon::from_rgba(rgba, size, size).ok()
}

impl Tray {
    /// Must be called on the UI thread after the event loop exists.
    pub fn new(ctx: &egui::Context, tr: &Tr) -> Option<Self> {
        let open = MenuItem::new(tr.tray_open, true, None);
        let toggle = CheckMenuItem::new(tr.tray_toggle, true, false, None);
        let quit = MenuItem::new(tr.tray_quit, true, None);
        let menu = Menu::new();
        menu.append_items(&[&open, &toggle, &PredefinedMenuItem::separator(), &quit]).ok()?;

        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip(tr.tray_tip_off)
            .with_icon(make_icon(false)?)
            .build()
            .ok()?;

        let (tx, rx) = channel();
        let (open_id, toggle_id, quit_id) = (open.id().clone(), toggle.id().clone(), quit.id().clone());
        {
            let tx = tx.clone();
            let ctx = ctx.clone();
            MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
                let action = if e.id == open_id {
                    TrayAction::Show
                } else if e.id == toggle_id {
                    TrayAction::Toggle
                } else if e.id == quit_id {
                    TrayAction::Quit
                } else {
                    return;
                };
                let _ = tx.send(action);
                ctx.request_repaint();
            })));
        }
        {
            let ctx = ctx.clone();
            TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
                if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                    let _ = tx.send(TrayAction::Show);
                    ctx.request_repaint();
                }
            }));
        }
        Some(Self { icon, open, toggle, quit, rx, shown_on: None })
    }

    pub fn poll(&self) -> Option<TrayAction> {
        self.rx.try_recv().ok()
    }

    /// Keeps icon, tooltip, check state and labels in sync.
    pub fn sync(&mut self, on: bool, tr: &Tr) {
        self.toggle.set_checked(on);
        if self.shown_on != Some(on) {
            let _ = self.icon.set_icon(make_icon(on));
            let _ = self.icon.set_tooltip(Some(if on { tr.tray_tip_on } else { tr.tray_tip_off }));
            self.shown_on = Some(on);
        }
    }

    pub fn relabel(&mut self, tr: &Tr) {
        self.open.set_text(tr.tray_open);
        self.toggle.set_text(tr.tray_toggle);
        self.quit.set_text(tr.tray_quit);
        self.shown_on = None;
    }
}
