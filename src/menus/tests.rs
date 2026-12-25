use egui::{pos2, vec2, Context, Event, Key, Modifiers, PointerButton, Pos2, Rect, Ui};

/// Render the real menu bar or a toolbar and drive it with pointer events.
pub(crate) struct TestPanel<F> {
    ctx: Context,
    window: Rect,
    draw: F,
}

impl<F: FnMut(&mut Ui)> TestPanel<F> {
    pub fn new(size: egui::Vec2, draw: F) -> Self {
        Self {
            ctx: Context::default(),
            window: Rect::from_min_size(Pos2::ZERO, size),
            draw,
        }
    }

    pub fn frame(&mut self, events: Vec<Event>) -> egui::FullOutput {
        let input = egui::RawInput {
            screen_rect: Some(self.window),
            events,
            ..Default::default()
        };
        let mut out = self.ctx.run_ui(input, |ui| {
            egui::Panel::top("menu").show(ui, &mut self.draw);
        });
        // Nothing is painted here, and egui (in debug builds) panics when these are dropped.
        out.textures_delta.clear();
        out
    }

    pub fn label(&self, out: &egui::FullOutput, name: &str) -> Option<Rect> {
        out.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == name => {
                let rect = Rect::from_min_size(t.pos, t.galley.size());
                s.clip_rect
                    .intersect(self.window)
                    .contains_rect(rect)
                    .then_some(rect)
            }
            _ => None,
        })
    }

    pub fn click(&mut self, pos: Pos2) -> egui::FullOutput {
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(pos)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)])
    }

    pub fn open(&mut self, name: &str) -> egui::FullOutput {
        let bar = self.frame(vec![]);
        let pos = self
            .label(&bar, name)
            .unwrap_or_else(|| panic!("missing {name}"))
            .center();
        self.click(pos);
        self.frame(vec![]);
        self.frame(vec![])
    }

    pub fn scroll_down(&mut self, pointer: Pos2) -> egui::FullOutput {
        for _ in 0..30 {
            self.frame(vec![
                Event::PointerMoved(pointer),
                Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0.0, -60.0),
                    phase: egui::TouchPhase::Move,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
        self.frame(vec![])
    }

    pub fn is_open(&self) -> bool {
        egui::Popup::is_any_open(&self.ctx)
    }
}

#[derive(Default)]
struct Frame {
    file: Option<Pos2>,
    submenu: Option<Pos2>,
    track: Option<Pos2>,
    first: Option<Rect>,
    last: Option<Rect>,
    focused: Option<(usize, bool)>,
    activated: Option<usize>,
}

impl Frame {
    fn items(&mut self, ui: &mut Ui) {
        let clip = ui.clip_rect();
        for n in 0..30 {
            let item = ui.button(format!("Отчёт за декабрь {n}.log"));
            let visible = clip.contains_rect(item.rect);
            if n == 0 {
                self.first = visible.then_some(item.rect);
                // Aim inside the gutter, just above the bottom of the track.
                let gutter = ui.spacing().scroll.allocated_width();
                self.track = Some(pos2(item.rect.right() + gutter / 2.0, clip.bottom() - 6.0));
            }
            if n == 29 {
                self.last = visible.then_some(item.rect);
            }
            if item.has_focus() {
                self.focused = Some((n, visible));
            }
            if item.clicked() {
                self.activated = Some(n);
            }
        }
    }
}

#[derive(Default)]
struct TestMenu {
    ctx: Context,
    nested: bool,
}

impl TestMenu {
    fn frame(&self, events: Vec<Event>) -> Frame {
        let mut frame = Frame::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 270.0))),
            events,
            ..Default::default()
        };
        let mut out = self.ctx.run_ui(input, |ui| {
            frame = Frame::default();
            egui::Panel::top("bar").show(ui, |ui| {
                egui::MenuBar::new().ui(ui, |ui| {
                    let file = super::button(ui, "File", |ui| {
                        if self.nested {
                            let child = super::button(ui, "Recent", |ui| frame.items(ui));
                            frame.submenu = Some(child.response.rect.center());
                        } else {
                            frame.items(ui);
                        }
                    });
                    frame.file = Some(file.response.rect.center());
                });
            });
            egui::CentralPanel::default().show(ui, |ui| {
                let response = ui.allocate_response(ui.available_size(), egui::Sense::click());
                crate::view::context_menu::show(&response, false, |ui| frame.items(ui));
            });
        });
        out.textures_delta.clear();
        frame
    }

    fn click(&self, pos: Pos2, button: PointerButton) -> Frame {
        self.frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.frame(vec![Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: Modifiers::NONE,
            }]);
        }
        self.frame(vec![]);
        self.frame(vec![])
    }

    fn open(&self) -> Frame {
        let file = self.frame(vec![]).file.unwrap();
        let root = self.click(file, PointerButton::Primary);
        if self.nested {
            self.click(root.submenu.unwrap(), PointerButton::Primary)
        } else {
            root
        }
    }
}

#[test]
fn track_click_scrolls_without_dismissing_either_level() {
    for nested in [false, true] {
        let menu = TestMenu {
            nested,
            ..Default::default()
        };
        let top = menu.open();
        assert!(top.first.is_some() && top.last.is_none());
        let bottom = menu.click(top.track.unwrap(), PointerButton::Primary);
        assert!(bottom.first.is_none());
        let last = bottom.last.unwrap();
        menu.click(last.center(), PointerButton::Primary);
        assert!(!egui::Popup::is_any_open(&menu.ctx));
    }
}

#[test]
fn tab_reveals_the_item_activated_by_enter() {
    let menu = TestMenu::default();
    menu.open();
    let key = |key, pressed| Event::Key {
        key,
        pressed,
        physical_key: None,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    for _ in 0..20 {
        menu.frame(vec![key(Key::Tab, true)]);
        menu.frame(vec![key(Key::Tab, false)]);
    }
    let frame = menu.frame(vec![]);
    let (index, visible) = frame.focused.unwrap();
    assert!(visible && frame.first.is_none());
    assert_eq!(
        menu.frame(vec![key(Key::Enter, true)]).activated,
        Some(index)
    );
}

#[test]
fn scrolling_preserves_single_line_labels() {
    let menu = TestMenu::default();
    menu.open();
    for _ in 0..20 {
        menu.frame(vec![]);
    }
    let first = menu.frame(vec![]).first.unwrap();
    let row = egui::Style::default().spacing.interact_size.y;
    assert!(
        first.height() <= row,
        "first row height was {}",
        first.height()
    );
}

#[test]
fn another_right_click_resets_the_text_menu() {
    let menu = TestMenu::default();
    menu.frame(vec![]);
    let top = menu.click(pos2(40.0, 100.0), PointerButton::Secondary);
    let bottom = menu.click(top.track.unwrap(), PointerButton::Primary);
    assert!(bottom.last.is_some());
    let reopened = menu.click(pos2(500.0, 100.0), PointerButton::Secondary);
    assert!(reopened.first.unwrap().left() >= 500.0);
    assert!(reopened.last.is_none());
}
