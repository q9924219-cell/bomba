use super::*;
pub const LABEL: Color32 = Color32::from_gray(0x8a);
pub const DIM: Color32 = Color32::from_gray(0x6e);
pub const RULE: Color32 = Color32::from_gray(0x22);
pub const BORDER: Color32 = Color32::from_gray(0x44);
pub const LEFT: Align2 = Align2::LEFT_CENTER;
pub const CENTER: Align2 = Align2::CENTER_CENTER;
pub const RIGHT: Align2 = Align2::RIGHT_CENTER;
pub fn style(ctx: &Context) {
    let path = PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into()))
        .join("Fonts");
    let mut fonts = FontDefinitions::default();
    for file in ["seguisym.ttf", "segoeui.ttf"] {
        if let Ok(data) = std::fs::read(path.join(file)) {
            fonts
                .font_data
                .insert(file.into(), FontData::from_owned(data).into());
            fonts
                .families
                .get_mut(&FontFamily::Proportional)
                .unwrap()
                .insert(0, file.into());
        }
    }
    ctx.set_fonts(fonts);
    let mut v = Visuals::dark();
    v.selection.bg_fill = BORDER;
    v.selection.stroke = Stroke::new(1_f32, WHITE);
    v.panel_fill = BLACK;
    v.extreme_bg_color = BLACK;
    v.override_text_color = Some(WHITE);
    v.window_shadow = Shadow::NONE;
    v.popup_shadow = Shadow::NONE;
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.override_font_id = Some(FontId::proportional(15.));
        s.spacing.item_spacing = Vec2::ZERO;
    });
}
pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}
pub fn txt(ui: &Ui, x: f32, y: f32, a: Align2, size: f32, color: Color32, s: &str) {
    ui.painter()
        .text(pos2(x, y), a, s, FontId::proportional(size), color);
}
pub fn width(ui: &Ui, s: &str, size: f32) -> f32 {
    ui.painter()
        .layout_no_wrap(s.into(), FontId::proportional(size), WHITE)
        .size()
        .x
}
pub fn fit(ui: &Ui, s: &str, size: f32, w: f32) -> String {
    if width(ui, s, size) <= w {
        return s.into();
    }
    let mut cut: String = s.chars().take(60).collect();
    while !cut.is_empty() && width(ui, &format!("{cut}…"), size) > w {
        cut.pop();
    }
    format!("{cut}…")
}
pub fn center(ui: &Ui, y: f32, size: f32, color: Color32, s: &str) {
    let mut job =
        eframe::egui::text::LayoutJob::simple(s.into(), FontId::proportional(size), color, 372.);
    job.halign = Align::Center;
    let g = ui.painter().layout_job(job);
    ui.painter()
        .galley(pos2(210., y - g.size().y / 2.), g, color);
}
pub fn hit(ui: &Ui, r: Rect) -> bool {
    ui.interact(
        r,
        ui.id()
            .with((r.min.x.to_bits(), r.min.y.to_bits(), r.width().to_bits())),
        Sense::click(),
    )
    .on_hover_cursor(CursorIcon::PointingHand)
    .clicked()
}
pub fn line(ui: &Ui, x: f32, y: f32, w: f32, c: Color32) {
    ui.painter().rect_filled(rect(x, y, w, 1.), 0., c);
}
pub fn home(
    ui: &Ui,
    closed: bool,
    lean: Option<&str>,
    boost: Option<&str>,
    warning: Option<&str>,
) -> Option<usize> {
    title(ui, "What do you want to do?");
    for (i, (a, b)) in [
        (
            "Record a ride",
            "Ride for a minute and find out what to change",
        ),
        ("See what to change", "Results from your last ride"),
        ("Build a setup", "Pick a bike and track. No game needed"),
        ("My setups", "Load, edit or import a setup"),
        ("Track details", "Describe jumps, bumps, whoops and feel"),
        ("Lean assist", "Offline practice. Adjust and start"),
        ("Grip and power", "Adjust grip and power offline"),
    ]
    .iter()
    .enumerate()
    {
        let y = 93. + 56. * i as f32;
        let area = rect(24., y, 372., 56.);
        txt(ui, 24., y + 16., LEFT, 20., WHITE, a);
        txt(ui, 24., y + 39., LEFT, 15., LABEL, b);
        txt(ui, 392., y + 28., CENTER, 20., LABEL, "›");
        if let Some(t) = match i {
            5 => lean,
            6 => boost,
            _ => None,
        } {
            txt(ui, 370., y + 18., RIGHT, 15., WHITE, t)
        }
        line(ui, 24., y + 55., 372., RULE);
        if hit(ui, area) {
            return Some(i);
        }
    }
    if let Some(w) = warning {
        center(ui, 501., 15., LABEL, w)
    }
    if closed {
        center(ui, 526., 15., LABEL, "MX Simulator is closed")
    }
    None
}
pub fn top(ui: &Ui, s: &str) -> bool {
    txt(ui, 24., 29., LEFT, 15., WHITE, s);
    hit(ui, rect(18., 12., 86., 36.)) || ui.input(|i| i.key_pressed(Key::Escape))
}
pub fn home_link(ui: &Ui) -> bool {
    top(ui, "‹ Home")
}
pub fn back(ui: &Ui) -> bool {
    txt(ui, 24., 29., LEFT, 15., WHITE, "‹ Back");
    hit(ui, rect(18., 12., 74., 36.)) || ui.input(|i| i.key_pressed(Key::Escape))
}
pub fn title(ui: &Ui, s: &str) {
    txt(ui, 24., 71., LEFT, 24., WHITE, &fit(ui, s, 24., 372.))
}
pub fn link(ui: &Ui, y: f32, s: &str) -> bool {
    let w = width(ui, s, 15.);
    txt(ui, 396., y, RIGHT, 15., LABEL, s);
    hit(ui, rect(390. - w, y - 15., w + 12., 30.))
}
pub fn row(ui: &Ui, y: f32, name: &str, value: &str, step: bool) -> i32 {
    txt(ui, 24., y, LEFT, 15., LABEL, &fit(ui, name, 15., 190.));
    if step {
        txt(ui, 236., y, CENTER, 15., DIM, "‹")
    }
    txt(
        ui,
        311.,
        y,
        CENTER,
        15.,
        if value == "Auto" { DIM } else { WHITE },
        &fit(ui, value, 15., 130.),
    );
    txt(ui, 386., y, CENTER, 15., DIM, "›");
    line(ui, 24., y + 17., 372., RULE);
    if step && hit(ui, rect(216., y - 18., 39., 36.)) {
        -1
    } else if hit(
        ui,
        rect(
            if step { 255. } else { 24. },
            y - 18.,
            if step { 141. } else { 372. },
            36.,
        ),
    ) {
        1
    } else {
        0
    }
}
pub fn cycle(i: usize, d: i32, len: usize) -> usize {
    (i as i32 + d).rem_euclid(len.max(1) as i32) as usize
}
fn warning_active(ui: &Ui) -> bool {
    ui.ctx()
        .data(|d| d.get_temp::<f64>(Id::new("warning-time")))
        .is_some_and(|t| t > ui.input(|i| i.time))
}
pub fn focus_name(ui: &Ui) {
    ui.memory_mut(|m| m.request_focus(Id::new("setup-name")));
}
pub fn missing(ui: &Ui, message: &str) {
    center(
        ui,
        466.,
        15.,
        if warning_active(ui) { WHITE } else { LABEL },
        message,
    )
}
pub fn field(ui: &mut Ui, y: f32, name: &str, s: &mut String) {
    txt(ui, 24., y, LEFT, 15., LABEL, name);
    let area = rect(226., y - 14., 170., 28.);
    let focus = ui.memory(|m| m.has_focus(Id::new("setup-name")));
    ui.painter().rect_stroke(
        area,
        0.,
        Stroke::new(
            1_f32,
            if focus || warning_active(ui) && s.trim().is_empty() {
                WHITE
            } else {
                BORDER
            },
        ),
        StrokeKind::Inside,
    );
    ui.put(
        rect(230., y - 13., 162., 26.),
        TextEdit::singleline(s)
            .id(Id::new("setup-name"))
            .frame(false)
            .font(FontId::proportional(15.))
            .text_color(WHITE)
            .char_limit(38)
            .margin(vec2(0., 3.))
            .desired_width(162.)
            .horizontal_align(Align::Center),
    );
    line(ui, 24., y + 17., 372., RULE)
}
pub fn footer(ui: &Ui, left: &str, right: &str, enabled: bool) -> i32 {
    let mut action = 0;
    for (i, t) in [left, right].iter().enumerate() {
        if t.is_empty() {
            continue;
        }
        let single = left.is_empty() || right.is_empty();
        let r = rect(
            if i == 0 || single { 24. } else { 216. },
            488.,
            if single { 372. } else { 180. },
            48.,
        );
        let fill = if i == 0 {
            BLACK
        } else if enabled {
            WHITE
        } else {
            RULE
        };
        ui.painter().rect_filled(r, 0., fill);
        if i == 0 {
            ui.painter()
                .rect_stroke(r, 0., Stroke::new(1_f32, BORDER), StrokeKind::Inside);
        }
        txt(
            ui,
            r.center().x,
            512.,
            CENTER,
            15.,
            if i == 0 {
                WHITE
            } else if enabled {
                BLACK
            } else {
                DIM
            },
            t,
        );
        if hit(ui, r) {
            if !enabled && (i == 1 || left == "Set numbers myself") {
                let until = ui.input(|i| i.time) + 2.;
                ui.ctx()
                    .data_mut(|d| d.insert_temp(Id::new("warning-time"), until));
                ui.ctx().request_repaint_after(Duration::from_secs(2));
                focus_name(ui);
                continue;
            }
            action = if i == 0 { -1 } else { 1 }
        }
    }
    action
}
pub fn list(ui: &mut Ui, id: &str, top: f32, items: &[(String, String)]) -> Option<usize> {
    let mut selected = None;
    let bounds = rect(24., top, 372., 470. - top);
    ui.scope_builder(UiBuilder::new().max_rect(bounds), |ui| {
        ui.set_clip_rect(bounds);
        ScrollArea::vertical()
            .scroll_bar_visibility(scroll_area::ScrollBarVisibility::AlwaysHidden)
            .id_salt(id)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let (r, _) =
                    ui.allocate_exact_size(vec2(372., 52. * items.len() as f32), Sense::hover());
                for (i, (name, sub)) in items.iter().enumerate() {
                    let y = r.top() + 26. + 52. * i as f32;
                    if y + 26. < top || y - 26. > 470. {
                        continue;
                    }
                    let w = width(ui, sub, 15.).min(142.);
                    txt(ui, 24., y, LEFT, 17., WHITE, &fit(ui, name, 17., 337. - w));
                    txt(ui, 378., y, RIGHT, 15., LABEL, &fit(ui, sub, 15., 142.));
                    txt(ui, 389., y, CENTER, 15., LABEL, "›");
                    line(ui, 24., y + 25., 372., RULE);
                    let area = rect(24., y - 26., 372., 52.);
                    if ui
                        .interact(area, ui.id().with((id, i)), Sense::click())
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        selected = Some(i)
                    }
                }
            });
    });
    selected
}
pub fn columns(
    ui: &Ui,
    s: &[f64; 13],
    before: Option<&[f64; 13]>,
    edit: bool,
) -> Option<(usize, bool)> {
    let mut step = None;
    for (x, head) in [(24., "Fork"), (224., "Shock")] {
        txt(ui, x, 117., LEFT, 15., WHITE, head);
        line(ui, x, 133., 172., BORDER);
    }
    for i in 0..13 {
        let x = if i < 7 { 24. } else { 224. };
        let y = 154. + 40. * (i % 7) as f32;
        let label = ["HSC", "LSC", "HSR", "LSR", "Spring", "Preload", "Oil"][i % 7];
        txt(ui, x, y, LEFT, 15., LABEL, label);
        line(ui, x, y + 19., 172., RULE);
        let n = format!("{}", s[i]);
        if edit {
            for (up, dx, t) in [(false, 98., "−"), (true, 160., "+")] {
                txt(ui, x + dx, y, CENTER, 15., LABEL, t);
                if hit(ui, rect(x + dx - 14., y - 18., 28., 36.)) {
                    step = Some((i, up))
                }
            }
            txt(ui, x + 129., y, CENTER, 15., WHITE, &fit(ui, &n, 15., 38.));
        } else if let Some(old) = before {
            let diff = old[i] != s[i];
            let str = if diff {
                format!("{} → {}", old[i], s[i])
            } else {
                n
            };
            txt(
                ui,
                x + 170.,
                y,
                RIGHT,
                15.,
                if diff { WHITE } else { LABEL },
                &fit(ui, &str, 15., 102.),
            )
        } else {
            txt(ui, x + 170., y, RIGHT, 15., WHITE, &fit(ui, &n, 15., 102.))
        }
    }
    step
}
pub fn command(ui: &Ui, s: &str) -> bool {
    title(ui, "Load it in the game");
    for (i, t) in [
        "1. Open MX Simulator and start a local race",
        "2. Press T to type",
        "3. Type this command, then press Enter",
    ]
    .iter()
    .enumerate()
    {
        txt(ui, 26., 120. + 32. * i as f32, LEFT, 15., WHITE, t)
    }
    let h = if width(ui, s, 20.) > 352. { 92. } else { 60. };
    ui.painter().rect_stroke(
        rect(24., 220., 372., h),
        0.,
        Stroke::new(1_f32, BORDER),
        StrokeKind::Inside,
    );
    if h == 60. {
        center(ui, 250., 20., WHITE, s)
    } else {
        let (a, b) = s.split_once(' ').unwrap_or((s, ""));
        center(ui, 238., 20., WHITE, a);
        center(ui, 278., 20., WHITE, b);
    }
    match footer(ui, "Copy", "Done", true) {
        -1 => copy_command(ui.ctx(), s),
        1 => return true,
        _ => {}
    }
    false
}

pub fn track_rows(ui: &mut Ui, t: Track, c: &mut Conditions, id: &str) {
    use mx_tuner::tune::conditions::{groups, rows};
    let bounds = rect(24., 100., 378., 360.);
    let sections = groups(t);
    let height = sections
        .iter()
        .map(|(_, ids)| 36. + 36. * ids.iter().filter(|&&i| c.visible(t, i)).count() as f32)
        .sum::<f32>();
    ui.scope_builder(UiBuilder::new().max_rect(bounds), |ui| {
        ui.set_clip_rect(bounds);
        let scroll = ScrollArea::vertical()
            .scroll_bar_visibility(scroll_area::ScrollBarVisibility::AlwaysHidden)
            .id_salt((id, c.sx))
            .auto_shrink([false, false]);
        let out = match ui.data(|d| d.get_temp::<f32>(Id::new("preview-offset"))) {
            Some(y) => scroll.vertical_scroll_offset(y.min(height - bounds.height())),
            None => scroll,
        }
        .show(ui, |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(372., height), Sense::hover());
            let mut y = r.top();
            for &(heading, ids) in sections {
                txt(ui, 24., y + 18., LEFT, 15., WHITE, heading);
                y += 36.;
                for &i in ids {
                    if !c.visible(t, i) {
                        continue;
                    }
                    let (label, opts) = rows(t)[i];
                    let v = c.v[i];
                    let label = if label == "Turns" { "Shape" } else { label };
                    let d = row(
                        ui,
                        y + 18.,
                        label,
                        if v == 0 { "Auto" } else { opts[v - 1] },
                        true,
                    );
                    c.v[i] = cycle(v, d, opts.len() + 1);
                    y += 36.;
                }
            }
        });
        let scale = bounds.height() / height;
        if scale < 1. {
            ui.painter().rect_filled(
                rect(
                    400.,
                    bounds.top() + scale * out.state.offset.y,
                    2.,
                    scale * bounds.height(),
                ),
                0.,
                DIM,
            );
        }
    });
}
