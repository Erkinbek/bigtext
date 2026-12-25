//! Shared sizing and scrolling for menu buttons, submenus and right-click menus.

use egui::containers::menu::{self, MenuButton, MenuConfig, MenuState};
use egui::{style::ScrollStyle, InnerResponse, IntoAtoms, Popup, PopupCloseBehavior, Response, Ui};

pub fn button<'a, R>(
    ui: &mut Ui,
    label: impl IntoAtoms<'a>,
    contents: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<Option<R>> {
    if menu::is_in_menu(ui) {
        // Submenus inherit the close behavior of the root popup.
        ui.menu_button(label, scrollable(false, contents))
    } else {
        custom_button(ui, egui::Button::new(label.into_atoms()), contents)
    }
}

/// Keep top-level menus below the menu bar, even when the popup would
/// normally move up to fit. Submenus can use the full window height.
pub fn top_menu(ui: &mut Ui, title: &str, max_height: f32, add: impl FnOnce(&mut Ui)) {
    root_button(ui, egui::Button::new(title), |ui| {
        show(ui, max_height, false, add)
    });
}

pub fn custom_button<R>(
    ui: &mut Ui,
    button: egui::Button<'_>,
    contents: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<Option<R>> {
    root_button(ui, button, scrollable(false, contents))
}

fn root_button<R>(
    ui: &mut Ui,
    button: egui::Button<'_>,
    contents: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<Option<R>> {
    let config = MenuConfig::find(ui).close_behavior(PopupCloseBehavior::CloseOnClickOutside);
    let (response, inner) = MenuButton::from_button(button)
        .config(config)
        .ui(ui, contents);
    InnerResponse::new(inner.map(|i| i.inner), response)
}

pub fn context(response: &Response, contents: impl FnOnce(&mut Ui)) {
    Popup::context_menu(response)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(scrollable(response.secondary_clicked(), contents));
}

pub fn scrollable<R>(
    reopened: bool,
    contents: impl FnOnce(&mut Ui) -> R,
) -> impl FnOnce(&mut Ui) -> R {
    move |ui| {
        // A submenu can shift up, so use the viewport, not the height below its parent item.
        let frame = egui::Frame::popup(ui.style()).total_margin().sum().y;
        let row = ui.spacing().interact_size.y + 2.0 * ui.spacing().item_spacing.y;
        let height = ui.ctx().content_rect().height() - row - frame;
        show(ui, height, reopened, contents)
    }
}

fn show<R>(ui: &mut Ui, height: f32, reopened: bool, contents: impl FnOnce(&mut Ui) -> R) -> R {
    ui.set_max_height(height.max(1.0));

    ui.spacing_mut().scroll = ScrollStyle {
        bar_width: 8.0,
        floating_allocated_width: 10.0,
        dormant_handle_opacity: 0.55,
        active_handle_opacity: 0.8,
        interact_handle_opacity: 1.0,
        ..ScrollStyle::thin()
    };
    // A second right click can move an existing popup without a new sizing pass.
    let mut area = egui::ScrollArea::vertical()
        .min_scrolled_height(0.0)
        .animated(false);
    if reopened || ui.is_sizing_pass() {
        area = area.vertical_scroll_offset(0.0);
    }
    let out = area.show(ui, |ui| {
        let inner = contents(ui);
        // Only the popup containing the focused item should scroll.
        if let Some(item) = ui
            .memory(|m| m.focused())
            .and_then(|id| ui.ctx().read_response(id))
            .filter(|item| item.layer_id == ui.layer_id())
        {
            if item.gained_focus() {
                item.scroll_to_me(None);
            } else if !ui.clip_rect().intersects(item.rect) {
                item.surrender_focus();
            }
        }
        // The content ends before the scrollbar. Let egui handle outside
        // clicks and leave submenu buttons open for touch navigation.
        if ui.input(|i| i.pointer.primary_clicked())
            && ui.rect_contains_pointer(ui.min_rect())
            && MenuState::from_ui(ui, |state, _| state.open_item.is_none())
        {
            ui.close();
        }
        inner
    });
    // The scrollbar first appears after measurement. Include its gutter
    // in the popup width so the widest label still fits on one line.
    if out.content_size.y > out.inner_rect.height().ceil() {
        ui.set_min_width(out.content_size.x + ui.spacing().scroll.allocated_width());
    }
    out.inner
}

#[cfg(test)]
pub(crate) mod tests;
