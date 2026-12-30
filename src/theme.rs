//! The classic look: grey bevelled controls, navy highlights, 16x16 pixel icons.

use eframe::egui::{self, *};

pub const FACE: Color32 = Color32::from_rgb(212, 208, 200);
pub const LIGHT: Color32 = Color32::WHITE;
pub const SHADOW: Color32 = Color32::from_rgb(128, 128, 128);
pub const DARK: Color32 = Color32::from_rgb(64, 64, 64);
pub const NAVY: Color32 = Color32::from_rgb(10, 36, 106);
pub const ERROR: Color32 = Color32::from_rgb(170, 0, 0);
const TITLE_END: Color32 = Color32::from_rgb(166, 202, 240);

pub fn apply(ctx: &Context) {
    ctx.set_theme(Theme::Light);
    load_font(ctx);
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Small, 11.0),
            (TextStyle::Body, 13.0),
            (TextStyle::Button, 13.0),
            (TextStyle::Heading, 15.0),
            (TextStyle::Monospace, 13.0),
        ]
        .into_iter()
        .map(|(s, size)| (s, FontId::proportional(size)))
        .collect();
        style.animation_time = 0.0;
        style.interaction.selectable_labels = false;
        let s = &mut style.spacing;
        s.item_spacing = vec2(6.0, 4.0);
        s.button_padding = vec2(6.0, 2.0);
        s.menu_margin = Margin::same(3);
        s.scroll = egui::style::ScrollStyle::solid();
        s.scroll.bar_width = 16.0;
        s.scroll.bar_inner_margin = 0.0;
        s.scroll.fade.strength = 0.0;

        let mut v = Visuals::light();
        v.override_text_color = None;
        v.panel_fill = FACE;
        v.window_fill = FACE;
        v.window_stroke = Stroke::new(1.0, DARK);
        v.window_corner_radius = CornerRadius::ZERO;
        v.menu_corner_radius = CornerRadius::ZERO;
        v.window_shadow = Shadow::NONE;
        v.popup_shadow = Shadow { offset: [2, 2], blur: 0, spread: 0, color: Color32::from_black_alpha(90) };
        v.selection.bg_fill = NAVY;
        v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
        v.extreme_bg_color = Color32::from_rgb(234, 232, 227);
        v.text_edit_bg_color = Some(Color32::WHITE);
        v.table.striped = false;
        let w = &mut v.widgets;
        for (state, fill, text) in [
            (&mut w.noninteractive, FACE, Color32::BLACK),
            (&mut w.inactive, FACE, Color32::BLACK),
            (&mut w.hovered, NAVY, Color32::WHITE),
            (&mut w.active, NAVY, Color32::WHITE),
            (&mut w.open, NAVY, Color32::WHITE),
        ] {
            state.weak_bg_fill = fill;
            state.bg_fill = FACE;
            state.fg_stroke = Stroke::new(1.0, text);
            state.bg_stroke = Stroke::new(1.0, SHADOW);
            state.corner_radius = CornerRadius::ZERO;
            state.expansion = 0.0;
        }
        v.table.header_stroke = Stroke::NONE;
        v.table.row_stroke = Stroke::NONE;
        v.table.column_stroke = Stroke::NONE;
        v.table.resize_stroke = Some(Stroke::NONE);
        v.table.hovered_row_fill = Some(Color32::TRANSPARENT);
        v.table.selected_row_fill = Some(NAVY);
        v.table.cell_margin = Margin::ZERO;
        style.visuals = v;
    });
}

/// Use the computer's own Tahoma or a close relative; fall back to egui's font.
fn load_font(ctx: &Context) {
    let found = [
        "C:/Windows/Fonts/tahoma.ttf",
        "/System/Library/Fonts/Supplemental/Tahoma.ttf",
        "/usr/share/fonts/truetype/msttcorefonts/Tahoma.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        "/usr/share/fonts/liberation-sans-fonts/LiberationSans-Regular.ttf",
        "/usr/share/fonts/liberation/LiberationSans-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ]
    .iter()
    .find_map(|p| std::fs::read(p).ok());
    if let Some(data) = found {
        let mut fonts = FontDefinitions::default();
        fonts.font_data.insert("classic".into(), FontData::from_owned(data).into());
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "classic".into());
        ctx.set_fonts(fonts);
    }
}

fn edges(p: &Painter, r: Rect, top_left: Color32, bottom_right: Color32) {
    let r = r.shrink(0.5);
    p.line_segment([r.left_bottom(), r.left_top()], Stroke::new(1.0, top_left));
    p.line_segment([r.left_top(), r.right_top()], Stroke::new(1.0, top_left));
    p.line_segment([r.right_top(), r.right_bottom()], Stroke::new(1.0, bottom_right));
    p.line_segment([r.right_bottom(), r.left_bottom()], Stroke::new(1.0, bottom_right));
}

pub fn raised(p: &Painter, r: Rect) {
    edges(p, r, LIGHT, DARK);
    edges(p, r.shrink(1.0), FACE, SHADOW);
}

pub fn sunken(p: &Painter, r: Rect) {
    edges(p, r, SHADOW, LIGHT);
    edges(p, r.shrink(1.0), DARK, FACE);
}

pub fn thin_sunken(p: &Painter, r: Rect) {
    edges(p, r, SHADOW, LIGHT);
}

/// A white (or given colour) area with a sunken border.
pub fn well<R>(ui: &mut Ui, fill: Color32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let out = Frame::NONE.fill(fill).inner_margin(2).show(ui, add);
    sunken(ui.painter(), out.response.rect);
    out.inner
}

pub fn text_field(ui: &mut Ui, text: &mut String, id: Id, width: f32, hidden: bool) -> Response {
    well(ui, Color32::WHITE, |ui| {
        ui.add(
            TextEdit::singleline(text)
                .id(id)
                .password(hidden)
                .frame(Frame::NONE)
                .margin(Margin::symmetric(3, 3))
                .desired_width(width - 10.0),
        )
    })
}

pub fn button(ui: &mut Ui, label: &str, enabled: bool) -> Response {
    let galley = ui.painter().layout_no_wrap(label.into(), FontId::proportional(13.0), Color32::BLACK);
    let size = vec2((galley.size().x + 20.0).max(78.0), 24.0);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    resp.widget_info(|| WidgetInfo::labeled(accesskit::Role::Button, enabled, label));
    let p = ui.painter();
    let down = resp.is_pointer_button_down_on();
    p.rect_filled(rect, 0.0, FACE);
    if down { sunken(p, rect) } else { raised(p, rect) }
    if resp.has_focus() {
        p.rect_stroke(rect.shrink(4.0), 0.0, Stroke::new(1.0, SHADOW), StrokeKind::Inside);
    }
    let pos = rect.center() - galley.size() / 2.0 + Vec2::splat(if down { 1.0 } else { 0.0 });
    label_at(p, pos, label, enabled);
    resp
}

/// Text, with the engraved look when disabled.
fn label_at(p: &Painter, pos: Pos2, text: &str, enabled: bool) {
    let font = FontId::proportional(13.0);
    if enabled {
        p.text(pos, Align2::LEFT_TOP, text, font, Color32::BLACK);
    } else {
        p.text(pos + vec2(1.0, 1.0), Align2::LEFT_TOP, text, font.clone(), LIGHT);
        p.text(pos, Align2::LEFT_TOP, text, font, SHADOW);
    }
}

/// Hovered text is white, for menus. Check boxes and the like must stay black.
pub fn black_text<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        let v = ui.visuals_mut();
        v.override_text_color = Some(Color32::BLACK);
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
            w.bg_fill = Color32::WHITE;
            w.fg_stroke.color = Color32::BLACK;
        }
        // Also fills the dot of a chosen radio button.
        v.selection.bg_fill = Color32::BLACK;
        add(ui)
    })
    .inner
}

pub fn checkbox(ui: &mut Ui, value: &mut bool, label: &str) -> Response {
    black_text(ui, |ui| ui.checkbox(value, label))
}

/// Toolbar button: flat until the mouse is over it.
pub fn tool(ui: &mut Ui, icons: &Icons, icon: Icon, label: &str, tip: &str, enabled: bool) -> bool {
    let text_width = ui
        .painter()
        .layout_no_wrap(label.into(), FontId::proportional(13.0), Color32::BLACK)
        .size()
        .x;
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(vec2((text_width + 12.0).max(54.0), 54.0), sense);
    resp.widget_info(|| WidgetInfo::labeled(accesskit::Role::Button, enabled, label));
    let p = ui.painter();
    let down = enabled && resp.is_pointer_button_down_on();
    if down {
        edges(p, rect, SHADOW, LIGHT);
    } else if enabled && (resp.hovered() || resp.has_focus()) {
        edges(p, rect, LIGHT, SHADOW);
    }
    let shift = Vec2::splat(if down { 1.0 } else { 0.0 });
    let at = Rect::from_min_size(pos2(rect.center().x.round() - 16.0, rect.top() + 3.0), Vec2::splat(32.0));
    icons.paint(p, icon, at.translate(shift), if enabled { 1.0 } else { 0.3 });
    let pos = pos2((rect.center().x - text_width / 2.0).round(), rect.bottom() - 18.0);
    label_at(p, pos + shift, label, enabled);
    resp.on_hover_text(tip).clicked()
}

pub fn tool_separator(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(4.0, 54.0), Sense::hover());
    let x = r.center().x.floor();
    ui.painter().vline(x + 0.5, r.y_range(), Stroke::new(1.0, SHADOW));
    ui.painter().vline(x + 1.5, r.y_range(), Stroke::new(1.0, LIGHT));
}

pub fn groove(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 2.0), Sense::hover());
    ui.painter().hline(r.x_range(), r.top() + 0.5, Stroke::new(1.0, SHADOW));
    ui.painter().hline(r.x_range(), r.top() + 1.5, Stroke::new(1.0, LIGHT));
}

/// A dialog box with a blue title bar. Returns true if X or Escape was used.
pub fn dialog(ctx: &Context, title: &str, width: f32, add: impl FnOnce(&mut Ui)) -> bool {
    let frame = Frame::NONE.fill(FACE).inner_margin(3);
    let out = Modal::new(Id::unique("dialog").with(title))
        .frame(frame)
        .backdrop_color(Color32::from_black_alpha(40))
        .show(ctx, |ui| {
            ui.set_width(width);
            let (bar, _) = ui.allocate_exact_size(vec2(width, 22.0), Sense::hover());
            let mut mesh = Mesh::default();
            for (pos, color) in [
                (bar.left_top(), NAVY),
                (bar.right_top(), TITLE_END),
                (bar.right_bottom(), TITLE_END),
                (bar.left_bottom(), NAVY),
            ] {
                mesh.colored_vertex(pos, color);
            }
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(0, 2, 3);
            ui.painter().add(Shape::mesh(mesh));
            let text = bar.left_center() + vec2(6.0, 0.0);
            // Drawn twice, half a pixel apart, to look bold.
            for dx in [0.0, 0.5] {
                ui.painter().text(text + vec2(dx, 0.0), Align2::LEFT_CENTER, title, FontId::proportional(13.0), LIGHT);
            }
            let x = Rect::from_center_size(bar.right_center() - vec2(12.0, 0.0), vec2(18.0, 16.0));
            // Not reachable with Tab: a stray Tab and Space must not throw away what was typed.
            let close = ui.interact(x, ui.scope_id().with("close"), Sense::CLICK);
            close.widget_info(|| WidgetInfo::labeled(accesskit::Role::Button, true, "Close window"));
            ui.painter().rect_filled(x, 0.0, FACE);
            raised(ui.painter(), x);
            let c = Rect::from_center_size(x.center(), Vec2::splat(7.0));
            for seg in [[c.left_top(), c.right_bottom()], [c.right_top(), c.left_bottom()]] {
                ui.painter().line_segment(seg, Stroke::new(1.5, Color32::BLACK));
            }
            Frame::NONE.inner_margin(12).show(ui, add);
            close.clicked()
        });
    raised(&ctx.layer_painter(out.response.layer_id), out.response.rect);
    out.inner || (out.is_top_modal && ctx.input(|i| i.key_pressed(Key::Escape)))
}

/// The old progress bar made of navy blocks.
pub fn progress_bar(ui: &mut Ui, fraction: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, Color32::WHITE);
    sunken(ui.painter(), r);
    let inner = r.shrink(3.0);
    let count = (inner.width() / 11.0).floor();
    for i in 0..(count * fraction.clamp(0.0, 1.0)).round() as usize {
        let min = inner.min + vec2(1.0 + i as f32 * 11.0, 0.0);
        ui.painter().rect_filled(Rect::from_min_size(min, vec2(9.0, inner.height())), 0.0, NAVY);
    }
}

// ---------------------------------------------------------------- icons

#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(usize)]
pub enum Icon {
    Folder, File, LockedFile, LockedFolder, Zip, Drive, Home,
    Back, Forward, Up, Refresh, Encrypt, Decrypt, Compress, Extract, Warning, Split, Join, Piece, LockedPiece, Peek,
}

pub struct Icons(Vec<TextureHandle>);

impl Icons {
    pub fn new(ctx: &Context) -> Self {
        Self(
            ICONS
                .iter()
                .enumerate()
                .map(|(i, art)| ctx.load_texture(format!("icon{i}"), pixels(art), TextureOptions::NEAREST))
                .collect(),
        )
    }

    pub fn paint(&self, p: &Painter, icon: Icon, rect: Rect, opacity: f32) {
        let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        p.image(self.0[icon as usize].id(), rect, uv, Color32::WHITE.gamma_multiply(opacity));
    }
}

/// The program's own icon, enlarged for the task bar.
pub fn app_icon() -> IconData {
    let small = pixels(ICONS[Icon::LockedFolder as usize]);
    let rgba = (0..64 * 64)
        .flat_map(|i| small.pixels()[(i / 64 / 4) * 16 + (i % 64) / 4].to_array())
        .collect();
    IconData { rgba, width: 64, height: 64 }
}

fn pixels(art: &str) -> ColorImage {
    let mut out = vec![Color32::TRANSPARENT; 256];
    for (y, row) in art.trim_matches('\n').lines().enumerate() {
        for (x, c) in row.chars().enumerate() {
            out[y * 16 + x] = match c {
                'K' => Color32::BLACK,
                'G' => SHADOW,
                'g' => Color32::from_rgb(192, 192, 192),
                'W' => Color32::WHITE,
                'Y' => Color32::from_rgb(255, 224, 112),
                'y' => Color32::from_rgb(176, 132, 16),
                'B' => Color32::from_rgb(16, 60, 160),
                'b' => Color32::from_rgb(120, 170, 240),
                'R' => Color32::from_rgb(200, 30, 30),
                'E' => Color32::from_rgb(20, 130, 50),
                'e' => Color32::from_rgb(110, 210, 120),
                _ => Color32::TRANSPARENT,
            };
        }
    }
    ColorImage::new([16, 16], out)
}

/// One per `Icon`, in the same order.
const ICONS: [&str; 21] = [
// Folder
"
................
................
..yyyyy.........
.yYYYYYy........
.yYYYYYYyyyyyy..
.yWWWWWWWWWWWYK.
.yWYYYYYYYYYYYK.
.yWYYYYYYYYYYYK.
.yWYYYYYYYYYYYK.
.yWYYYYYYYYYYYK.
.yWYYYYYYYYYYYK.
.yWYYYYYYYYYYYK.
.yyyyyyyyyyyyyK.
..KKKKKKKKKKKKK.
................
................",
// File
"
..GGGGGGGGG.....
..GWWWWWWWGG....
..GWWWWWWWGWG...
..GWWWWWWWGGGK..
..GWWWWWWWWWWK..
..GWggggggggWK..
..GWWWWWWWWWWK..
..GWggggggggWK..
..GWWWWWWWWWWK..
..GWggggggggWK..
..GWWWWWWWWWWK..
..GWgggggWWWWK..
..GWWWWWWWWWWK..
..GWWWWWWWWWWK..
..KKKKKKKKKKKK..
................",
// LockedFile
"
..GGGGGGGGG.....
..GWWWWWWWGG....
..GWWWWWWWGWG...
..GWWWWWWWGGGK..
..GWgggggggWWK..
..GWWWWWWWWWWK..
..GWggggKKKKWK..
..GWWWWKWWWWKK..
..GWgggKWWWWKK..
..GWWWKKKKKKKKK.
..GWggKYYYYYYYK.
..GWWWKYYYKYYYK.
..GWWWKYYYKYYYK.
..GWWWKYYYYYYYK.
..KKKKKKKKKKKKK.
................",
// LockedFolder
"
................
................
..yyyyy.........
.yYYYYYy........
.yYYYYYYyyyyyy..
.yWWWWWWWWWWWYK.
.yWYYYYYKKKKYYK.
.yWYYYYKYYYYKYK.
.yWYYYYKYYYYKYK.
.yWYYYKKKKKKKKK.
.yWYYYKggggggGK.
.yWYYYKggKKggGK.
.yyyyyKggKKggGK.
..KKKKKggggggGK.
......KKKKKKKKK.
................",
// Zip
"
................
..yyyyy.........
.yYYYYYy........
.yYYYYYYyyyyyy..
.yWWWWWKGWWWWYK.
.yWYYYYGKYYYYYK.
.yWYYYYKGYYYYYK.
.yWYYYYGKYYYYYK.
.yWYYYYKGYYYYYK.
.yWYYYKKKKYYYYK.
.yWYYYKWWKYYYYK.
.yWYYYKWWKYYYYK.
.yyyyyKKKKyyyyK.
..KKKKKKKKKKKKK.
................
................",
// Drive
"
................
................
................
................
..GGGGGGGGGGGG..
.GWWWWWWWWWWWGK.
.GWggggggggggGK.
.GWgKKKKKKKKgGK.
.GWggggggggggGK.
.GWgggggggeEgGK.
.GWggggggggggGK.
.GGGGGGGGGGGGGK.
..KKKKKKKKKKKKK.
................
................
................",
// Home
"
................
.......RR.......
......RRRR..KK..
.....RRWWRR.KK..
....RRWWWWRRKK..
...RRWWWWWWRRK..
..RRWWWWWWWWRR..
.RRWWWWWWWWWWRR.
...GWbbWWyyWWK..
...GWbbWWyyWWK..
...GWWWWWyyWWK..
...GWWWWWyyWWK..
...GWWWWWyyWWK..
...KKKKKKKKKKK..
................
................",
// Back
"
................
................
......KK........
.....KEK........
....KEeK........
...KEeeKKKKKKK..
..KEeeeeeeeeeK..
.KEeeeeeeeeeeK..
.KEEEEEEEEEEEK..
..KEEEEEEEEEEK..
...KEEEKKKKKKK..
....KEEK........
.....KEK........
......KK........
................
................",
// Forward
"
................
................
........KK......
........KEK.....
........KeEK....
..KKKKKKKeeEK...
..KeeeeeeeeeEK..
..KeeeeeeeeeeEK.
..KEEEEEEEEEEEK.
..KEEEEEEEEEEK..
..KKKKKKKEEEK...
........KEEK....
........KEK.....
........KK......
................
................",
// Up
"
................
..yyyyy.........
.yYYYYYy........
.yYYYYYYyyyyyy..
.yWWWWWWWWWWWYK.
.yWYYYYKYYYYYYK.
.yWYYYKKKYYYYYK.
.yWYYKKKKKYYYYK.
.yWYYYYKYYYYYYK.
.yWYYYYKYYYYYYK.
.yWYYYYKKKKKYYK.
.yWYYYYYYYYYYYK.
.yyyyyyyyyyyyyK.
..KKKKKKKKKKKKK.
................
................",
// Refresh
"
................
................
.....EEEEE..E...
....EEEEEEEEE...
...EE.....EEE...
..EE.....EEEE...
..EE............
..EE............
............EE..
............EE..
...EEEE.....EE..
...EEE.....EE...
...EEEEEEEEE....
...E..EEEEE.....
................
................",
// Encrypt
"
................
.....KKKKK......
....KGgggGK.....
...KGgKKKgGK....
...KgK...KgK....
...KgK...KgK....
...KgK...KgK....
..KKKKKKKKKKK...
..KYYYYYYYYyK...
..KYYYYKYYYyK...
..KYYYKKKYYyK...
..KYYYYKYYYyK...
..KYYYYKYYYyK...
..KyyyyyyyyyK...
..KKKKKKKKKKK...
................",
// Decrypt
"
........KKKKK...
.......KGgggGK..
......KGgKKKgGK.
......KgK...KgK.
......KgK...KgK.
......KgK...KKK.
......KgK.......
..KKKKKKKKKKK...
..KYYYYYYYYyK...
..KYYYYKYYYyK...
..KYYYKKKYYyK...
..KYYYYKYYYyK...
..KYYYYKYYYyK...
..KyyyyyyyyyK...
..KKKKKKKKKKK...
................",
// Compress
"
.......KK.......
.......KK.......
.....KKKKKK.....
......KKKK......
.......KK.......
..yyyyyyyyyyyy..
..yYYYYKGYYYYK..
..yYYYYGKYYYYK..
..yYYYYKGYYYYK..
..yyyyyyyyyyyK..
.......KK.......
......KKKK......
.....KKKKKK.....
.......KK.......
.......KK.......
................",
// Extract
"
................
.........BBBBB..
..........BBBB..
.........BBBBB..
..yyyyy.BBB.BB..
.yYYYYYBBB...B..
.yYYYYBBByyyyy..
.yWWWWWBWWWWWYK.
.yWYYYYYYYYYYYK.
.yWYYYYYYYYYYYK.
.yWYYYYYYYYYYYK.
.yWYYYYYYYYYYYK.
.yyyyyyyyyyyyyK.
..KKKKKKKKKKKKK.
................
................",
// Warning
"
................
.......yy.......
......yYYy......
......yYYy......
.....yYYYYy.....
.....yYKKYy.....
....yYYKKYYy....
....yYYKKYYy....
...yYYYKKYYYy...
...yYYYKKYYYy...
..yYYYYYYYYYYy..
..yYYYYKKYYYYy..
.yYYYYYKKYYYYYy.
.yYYYYYYYYYYYYy.
.yyyyyyyyyyyyyy.
................",
// Split
"
................
..GGGGGGGGGGG...
..GWWWWWWWWWK...
..GWggggggGWK...
..GWWWWWWWWWK...
..KKKKKKKKKKK...
................
.RR.RR.RR.RR.RR.
................
..GGGGGGGGGGG...
..GWggggggGWK...
..GWWWWWWWWWK...
..GWggggggGWK...
..GWWWWWWWWWK...
..KKKKKKKKKKK...
................",
// Join
"
..GGGGGGGGGGG...
..GWWWWWWWWWK...
..GWggggggGWK...
..KKKKKKKKKKK...
......EEE.......
....EEEEEEE.....
.....EEEEE......
......EEE.......
.......E........
......EEE.......
.....EEEEE......
....EEEEEEE.....
......EEE.......
..GGGGGGGGGGG...
..GWggggggGWK...
..KKKKKKKKKKK...",
// Piece
"
..GGGGGGGGG.....
..GWWWWWWWGG....
..GWWWWWWWGWG...
..GWWWWWWWGGGK..
..GWWWWWWWWWWK..
..GWggggggggWK..
..GWWWWWWWWWWK..
..GWggggggggWK..
..GWWWWWWWWWWK..
..GWggggggWWWK..
..GKWWGKWWGKWK..
..K.KGK.KGK.KK..
................
................
................
................",
// LockedPiece
"
..GGGGGGGGG.....
..GWWWWWWWGG....
..GWWWWWWWGWG...
..GWWWWWWWGGGK..
..GWWWWWWWWWWK..
..GWggggggggWK..
..GWWWWWWKKKKK..
..GWggggKgggWK..
..GWWWWWKWWWWK..
..GWgggKKKKKKKK.
..GKWWGKYYYYYYK.
..K.KGKKYYKKYYK.
.......KYYKKYYK.
.......KYYYYYYK.
.......KKKKKKKK.
................",
// Peek
"
................
....KKKKK.......
..KKbbbbbKK.....
.KbbWWbbbbbK....
.KbWWbbbbbbK....
KbbWbbbbbbbbK...
KbbbbbbbbbbbK...
KbbbbbbbbbbbK...
KbbbbbbbbbbbK...
.KbbbbbbbbbK....
.KbbbbbbbbbKK...
..KKbbbbbKKyyK..
....KKKKK.KyyyK.
...........KyyyK
............KyyK
.............KK.",
];

#[test]
fn icon_art_is_16_by_16() {
    for (i, art) in ICONS.iter().enumerate() {
        let rows: Vec<_> = art.trim_matches('\n').lines().collect();
        assert_eq!(rows.len(), 16, "icon {i}");
        for (y, row) in rows.iter().enumerate() {
            assert_eq!(row.len(), 16, "icon {i} row {y}");
        }
    }
}
