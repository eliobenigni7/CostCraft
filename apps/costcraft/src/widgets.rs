//! Figures, tables and form fields shared by the pages.

use std::borrow::Cow;
use std::ops::Range;

use costcraft_core::Decimal;
use egui::accesskit::Role;
use egui::{
    Align, Align2, Button, Color32, FontId, Label, Layout, Rect, Response, RichText, ScrollArea,
    Sense, Stroke, TextEdit, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};

use crate::theme::{self, palette};

/// Grouped digits with a real minus sign: `−1,234.50`.
pub fn grouped(value: Decimal, decimals: u8) -> String {
    group(&value.to_fixed(decimals))
}

/// All the decimals a value has.
pub fn exact(value: Decimal) -> String {
    group(&value.to_string())
}

/// All the decimals an amount of money has, and at least two.
pub fn exact_money(value: Decimal) -> String {
    if value == value.round(2) {
        grouped(value, 2)
    } else {
        exact(value)
    }
}

fn group(text: &str) -> String {
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => ("\u{2212}", rest),
        None => ("", text),
    };
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let mut out = String::from(sign);
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if !fraction.is_empty() {
        out.push('.');
        out.push_str(fraction);
    }
    out
}

/// A change, with its sign always shown.
pub fn signed(value: Decimal, decimals: u8) -> String {
    let text = grouped(value, decimals);
    if value.round(decimals) > Decimal::ZERO {
        format!("+{text}")
    } else {
        text
    }
}

/// `part` of `whole` with one decimal, or a dash when there is no whole.
pub fn percent(part: Decimal, whole: Decimal) -> String {
    match part.mul_div(Decimal::HUNDRED, whole) {
        Some(p) => format!("{}%", grouped(p, 1)),
        None => "–".into(),
    }
}

/// How long a mark is next to the longest one. Drawing only.
pub fn ratio(part: Decimal, whole: Decimal) -> f32 {
    if whole.is_zero() {
        0.0
    } else {
        ((part.abs().to_f64() / whole.abs().to_f64()) as f32).clamp(0.0, 1.0)
    }
}

pub fn count(n: usize) -> String {
    group(&n.to_string())
}

pub fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", count(n), if n == 1 { one } else { many })
}

/// Reads a number as typed, with or without grouping.
pub fn read_number(text: &str) -> Result<Decimal, String> {
    let plain: String = text
        .chars()
        .filter(|c| *c != ',' && *c != ' ' && *c != '\u{a0}')
        .map(|c| if c == '\u{2212}' { '-' } else { c })
        .collect();
    match Decimal::parse(&plain) {
        Ok((value, false)) => Ok(value),
        Ok((_, true)) => Err(format!("\"{text}\" has more than twelve decimals")),
        Err(_) => Err(format!("\"{text}\" is not a number")),
    }
}

// ---- text ------------------------------------------------------------------------------------

/// A window over the page that has to be answered first.
pub fn dialog(ui: &Ui, id: &str) -> egui::Modal {
    egui::Modal::new(egui::Id::unique(id))
        .frame(egui::Frame::popup(ui.style()).inner_margin(ui.spacing().window_margin))
}

/// A figure as a heading. The minus sign of these letters comes from another font and sits too
/// low; the dash does not.
pub fn headline(value: Decimal, decimals: u8) -> String {
    grouped(value, decimals).replace('\u{2212}', "\u{2013}")
}

pub fn page_title(ui: &mut Ui, title: &str, about: &str) {
    ui.add(Label::new(RichText::new(title).font(theme::display(22.0))));
    if !about.is_empty() {
        ui.add_space(-2.0);
        weak(ui, about);
    }
    ui.add_space(10.0);
}

pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(theme::SECTION);
    ui.label(RichText::new(title).font(theme::display(15.0)));
    ui.add_space(2.0);
}

pub fn weak(ui: &mut Ui, text: impl Into<String>) -> Response {
    let color = palette(ui).weak;
    ui.add(Label::new(RichText::new(text).color(color)).wrap())
}

pub fn bold(text: impl Into<String>) -> RichText {
    RichText::new(text).font(theme::strong())
}

/// What an empty page says, and what to do about it.
pub fn empty(ui: &mut Ui, title: &str, text: &str) {
    ui.add_space(28.0);
    ui.label(RichText::new(title).font(theme::display(17.0)));
    ui.scope(|ui| {
        ui.set_max_width(560.0);
        weak(ui, text);
    });
    ui.add_space(6.0);
}

// ---- controls --------------------------------------------------------------------------------

pub fn primary(ui: &mut Ui, enabled: bool, text: &str) -> Response {
    let p = palette(ui);
    let label = RichText::new(text).color(if enabled { p.on_accent } else { p.weak });
    let mut button = Button::new(label);
    if enabled {
        button = button.fill(p.accent).stroke(Stroke::new(1.0, p.accent));
    }
    let response = ui.add_enabled(enabled, button);
    focus_ring(ui, &response);
    response
}

/// Buttons with their own fill do not show the focus by themselves.
pub fn focus_ring(ui: &Ui, response: &Response) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.expand(2.0),
            4.0,
            Stroke::new(2.0, palette(ui).accent),
            egui::StrokeKind::Outside,
        );
    }
}

/// Text that acts, such as a rule's name that opens the rule.
pub fn link(ui: &mut Ui, text: &str, name: &str) -> Response {
    let p = palette(ui);
    let response = ui
        .add(
            Button::new(RichText::new(text).color(p.accent))
                .frame(false)
                .truncate(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.hovered() || response.has_focus() {
        let r = response.rect;
        ui.painter()
            .hline(r.x_range(), r.bottom() - 2.0, Stroke::new(1.0, p.accent));
    }
    focus_ring(ui, &response);
    if name.is_empty() {
        response
    } else {
        response.accessible_name(name)
    }
}

/// Text that acts and only shows it under the pointer, for tables full of it.
pub fn act(ui: &mut Ui, text: RichText, name: &str) -> Response {
    let response = ui
        .add(Button::new(text).frame(false).truncate())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    if response.hovered() {
        let r = response.rect;
        let line = Stroke::new(1.0, palette(ui).accent);
        ui.painter().hline(r.x_range(), r.bottom() - 2.0, line);
    }
    focus_ring(ui, &response);
    response
}

/// Fades what is out of date, but not for a wait too short to notice.
pub fn fade(ui: &mut Ui, id: egui::Id, stale: bool) {
    let part = ui.ctx().animate_bool_with_time(id, stale, 0.8);
    ui.multiply_opacity(1.0 - 0.55 * part);
}

/// Switches between views of a page.
pub fn tabs<T: PartialEq + Copy>(ui: &mut Ui, current: &mut T, items: &[(T, &str)]) {
    let p = palette(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 18.0;
        for (value, name) in items {
            let on = value == current;
            let text = RichText::new(*name)
                .font(theme::display(14.0))
                .color(if on { p.ink } else { p.weak });
            let response = ui.add(Button::new(text).frame(false).min_size(vec2(0.0, 28.0)));
            response.widget_info(|| WidgetInfo::selected(Role::Tab, true, on, name));
            if on || response.hovered() {
                let color = if on { p.accent } else { p.line_strong };
                let r = response.rect;
                ui.painter()
                    .hline(r.x_range(), r.bottom(), Stroke::new(2.0, color));
            }
            focus_ring(ui, &response);
            if response.clicked() {
                *current = *value;
            }
        }
    });
    let y = ui.cursor().top() - 5.0;
    ui.painter()
        .hline(ui.max_rect().x_range(), y, Stroke::new(1.0, p.line));
    ui.add_space(4.0);
}

/// A drop-down list. True when the choice changed.
pub fn choose<T: PartialEq + Clone>(
    ui: &mut Ui,
    name: &str,
    current: &mut T,
    options: &[(T, String)],
    width: f32,
) -> bool {
    let shown = options
        .iter()
        .find(|(v, _)| v == current)
        .map_or("Choose…", |(_, t)| t.as_str());
    let mut changed = false;
    egui::ComboBox::from_id_salt(name)
        .width(width)
        .truncate()
        .selected_text(shown)
        .show_ui(ui, |ui| {
            for (value, text) in options {
                if ui.selectable_label(value == current, text).clicked() {
                    changed = value != current;
                    *current = value.clone();
                    // Only the pointer closes it by itself.
                    ui.close();
                }
            }
        })
        .response
        .accessible_name(name);
    changed
}

/// A caption above whatever `add` draws.
pub fn captioned<R>(ui: &mut Ui, caption: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        let color = palette(ui).weak;
        ui.label(RichText::new(caption).font(theme::small()).color(color));
        add(ui)
    })
    .inner
}

/// A caption with a one-line text field below it.
pub fn field(ui: &mut Ui, caption: &str, text: &mut String, width: f32) -> Response {
    captioned(ui, caption, |ui| input(ui, caption, text, width))
}

pub fn input(ui: &mut Ui, name: &str, text: &mut String, width: f32) -> Response {
    ui.add(
        TextEdit::singleline(text)
            .desired_width(width)
            .margin(egui::Margin::symmetric(7, 4)),
    )
    .accessible_name(name)
}

pub fn search(ui: &mut Ui, name: &str, text: &mut String, width: f32) -> Response {
    ui.add(
        TextEdit::singleline(text)
            .desired_width(width)
            .margin(egui::Margin::symmetric(7, 4))
            .hint_text(name),
    )
    .accessible_name(name)
}

/// A month typed as `2026-03`. Empty when `optional`. Returns the problem, if any.
pub fn read_period(text: &str) -> Result<Option<costcraft_core::Period>, String> {
    if text.trim().is_empty() {
        Ok(None)
    } else {
        text.trim().parse().map(Some)
    }
}

/// The remaining width as two columns, the second as wide as asked; one below the other when
/// there is no room. `which` limits it to one of them.
pub fn split(
    ui: &mut Ui,
    right: f32,
    left_ui: impl FnOnce(&mut Ui),
    right_ui: impl FnOnce(&mut Ui),
) {
    let p = palette(ui);
    let all = ui.available_rect_before_wrap();
    let at = all.right() - right;
    let left = Rect::from_min_max(all.min, pos2(at - 16.0, all.bottom()));
    let rest = Rect::from_min_max(pos2(at, all.top()), all.max);
    ui.painter()
        .vline(at - 8.0, all.y_range(), Stroke::new(1.0, p.line));
    ui.scope_builder(UiBuilder::new().max_rect(left).id_salt("left"), left_ui);
    ui.scope_builder(UiBuilder::new().max_rect(rest).id_salt("right"), right_ui);
}

// ---- marks -----------------------------------------------------------------------------------

/// Diagonal lines, for pass-through objects and unknown values: never colour alone.
pub fn hatch(ui: &Ui, rect: Rect, color: Color32) {
    let painter = ui.painter_at(rect);
    let step = 5.0;
    let mut x = rect.left() - rect.height();
    // Aligned to the screen so that neighbours read as one surface.
    x -= x.rem_euclid(step);
    while x < rect.right() {
        painter.line_segment(
            [pos2(x, rect.bottom()), pos2(x + rect.height(), rect.top())],
            Stroke::new(1.0, color),
        );
        x += step;
    }
}

// ---- tables ----------------------------------------------------------------------------------

pub struct Column {
    title: Cow<'static, str>,
    /// Points, or the share of what is left with a minimum.
    width: f32,
    grows: bool,
    right: bool,
}

pub fn col(title: impl Into<Cow<'static, str>>, width: f32) -> Column {
    Column {
        title: title.into(),
        width,
        grows: false,
        right: false,
    }
}

/// A column of figures.
pub fn num(title: impl Into<Cow<'static, str>>, width: f32) -> Column {
    Column {
        right: true,
        ..col(title, width)
    }
}

/// A column that takes the remaining width, and at least this much.
pub fn wide(title: impl Into<Cow<'static, str>>, width: f32) -> Column {
    Column {
        grows: true,
        ..col(title, width)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sort {
    pub by: usize,
    pub descending: bool,
}

pub struct Table<'a> {
    id: &'a str,
    columns: Vec<Column>,
    sort: Option<&'a mut Option<Sort>>,
    row_height: f32,
    max_height: f32,
    total: bool,
    scroll_to: Option<usize>,
}

impl<'a> Table<'a> {
    pub fn new(id: &'a str, columns: Vec<Column>) -> Self {
        Self {
            id,
            columns,
            sort: None,
            row_height: theme::ROW,
            max_height: f32::INFINITY,
            total: false,
            scroll_to: None,
        }
    }

    pub fn sort(mut self, sort: &'a mut Option<Sort>) -> Self {
        self.sort = Some(sort);
        self
    }

    pub fn row_height(mut self, height: f32) -> Self {
        self.row_height = height;
        self
    }

    pub fn max_height(mut self, height: f32) -> Self {
        self.max_height = height;
        self
    }

    /// Calls the row function once more, with the number of rows, for a line below the table.
    pub fn with_total(mut self) -> Self {
        self.total = true;
        self
    }

    pub fn scroll_to(mut self, row: Option<usize>) -> Self {
        self.scroll_to = row;
        self
    }

    /// Draws the visible rows only.
    pub fn show(self, ui: &mut Ui, rows: usize, row: impl FnMut(&mut Row, usize)) {
        let least: f32 = self.columns.iter().map(|c| c.width).sum();
        if ui.available_width() < least {
            ScrollArea::horizontal()
                .id_salt((self.id, "across"))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.set_width(least);
                    self.body(ui, rows, row);
                });
        } else {
            self.body(ui, rows, row);
        }
    }

    fn body(mut self, ui: &mut Ui, rows: usize, mut row: impl FnMut(&mut Row, usize)) {
        ui.push_id(self.id, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let edges = self.edges(ui.available_width());
            self.header(ui, &edges);
            let below = if self.total {
                self.row_height + 2.0
            } else {
                0.0
            };
            let height = (ui.available_height() - below)
                .min(self.max_height)
                .max(self.row_height * 2.0);
            let line = self.row_height;
            let mut draw = |ui: &mut Ui, i: usize, is_total: bool| {
                let (rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), line), Sense::hover());
                let p = palette(ui);
                if is_total {
                    ui.painter()
                        .hline(rect.x_range(), rect.top(), Stroke::new(1.0, p.ink));
                } else {
                    ui.painter()
                        .hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, p.line));
                }
                let mut r = Row {
                    ui,
                    rect,
                    edges: &edges,
                    columns: &self.columns,
                    at: 0,
                    index: i,
                };
                row(&mut r, i);
            };
            let mut area = ScrollArea::vertical()
                .max_height(height)
                .min_scrolled_height(line * 2.0)
                .auto_shrink([false, true]);
            if let Some(at) = self.scroll_to {
                area = area.vertical_scroll_offset((at as f32 * line - height / 3.0).max(0.0));
            }
            area.show_rows(ui, line, rows, |ui, range: Range<usize>| {
                for i in range {
                    draw(ui, i, false);
                }
            });
            if self.total {
                ui.add_space(1.0);
                draw(ui, rows, true);
            }
        });
    }

    /// Where each column starts and ends, from the left of a row.
    fn edges(&self, width: f32) -> Vec<(f32, f32)> {
        let least: f32 = self.columns.iter().map(|c| c.width).sum();
        let growing = self.columns.iter().filter(|c| c.grows).count().max(1);
        let extra = (width - least).max(0.0) / growing as f32;
        let mut x = 0.0;
        self.columns
            .iter()
            .map(|c| {
                let start = x;
                x += c.width + if c.grows { extra } else { 0.0 };
                (start, x)
            })
            .collect()
    }

    fn header(&mut self, ui: &mut Ui, edges: &[(f32, f32)]) {
        let p = palette(ui);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
        let font = theme::display(12.0);
        for (i, (column, (from, to))) in self.columns.iter().zip(edges).enumerate() {
            let cell = cell_rect(rect, *from, *to);
            let sorted = self
                .sort
                .as_ref()
                .and_then(|s| s.filter(|s| s.by == i))
                .map(|s| s.descending);
            let title = RichText::new(&*column.title)
                .font(font.clone())
                .color(if sorted.is_some() { p.ink } else { p.weak });
            let mut child = ui.new_child(
                UiBuilder::new()
                    .max_rect(cell)
                    .id_salt(("head", i))
                    .layout(layout(column.right)),
            );
            let Some(sort) = self.sort.as_mut().filter(|_| !column.title.is_empty()) else {
                child.add(Label::new(title).truncate());
                continue;
            };
            let response = child
                .add(Button::new(title).frame(false).truncate())
                .accessible_name(format!("Sort by {}", column.title));
            focus_ring(ui, &response);
            if let Some(descending) = sorted {
                let r = response.rect;
                let x = if column.right {
                    r.left() - 8.0
                } else {
                    r.right() + 8.0
                };
                arrow(ui, pos2(x, r.center().y), descending, p.ink);
            }
            if response.clicked() {
                **sort = match sorted {
                    // Figures start from the largest, names from A.
                    None => Some(Sort {
                        by: i,
                        descending: column.right,
                    }),
                    Some(d) if d == column.right => Some(Sort {
                        by: i,
                        descending: !d,
                    }),
                    Some(_) => None,
                };
            }
        }
        ui.painter().hline(
            rect.x_range(),
            rect.bottom(),
            Stroke::new(1.0, p.line_strong),
        );
    }
}

fn arrow(ui: &Ui, center: egui::Pos2, down: bool, color: Color32) {
    let s = if down { 1.0 } else { -1.0 };
    ui.painter().add(egui::Shape::convex_polygon(
        vec![
            center + vec2(-3.5, -2.0 * s),
            center + vec2(3.5, -2.0 * s),
            center + vec2(0.0, 3.0 * s),
        ],
        color,
        Stroke::NONE,
    ));
}

fn cell_rect(row: Rect, from: f32, to: f32) -> Rect {
    Rect::from_min_max(
        pos2(row.left() + from + 5.0, row.top()),
        pos2(
            (row.left() + to - 5.0).max(row.left() + from + 5.0),
            row.bottom(),
        ),
    )
}

fn layout(right: bool) -> Layout {
    if right {
        Layout::right_to_left(Align::Center)
    } else {
        Layout::left_to_right(Align::Center)
    }
}

/// One line of a table. Cells are filled from left to right.
pub struct Row<'a> {
    ui: &'a mut Ui,
    pub rect: Rect,
    edges: &'a [(f32, f32)],
    columns: &'a [Column],
    at: usize,
    pub index: usize,
}

impl Row<'_> {
    pub fn palette(&self) -> theme::Palette {
        palette(self.ui)
    }

    /// Makes the whole line act. Call it before filling the cells, which stay on top.
    pub fn select(&mut self, on: bool, name: &str) -> Response {
        let p = self.palette();
        let id = self.ui.scope_id().with(("row", self.index));
        let response = self.ui.interact(self.rect, id, Sense::click());
        response.widget_info(|| WidgetInfo::selected(Role::Button, true, on, name));
        if on {
            self.ui.painter().rect_filled(self.rect, 0.0, p.accent_soft);
        } else if response.hovered() {
            self.ui.painter().rect_filled(self.rect, 0.0, p.frame);
        }
        if response.has_focus() {
            self.ui.painter().rect_stroke(
                self.rect.shrink(1.0),
                2.0,
                Stroke::new(2.0, p.accent),
                egui::StrokeKind::Inside,
            );
        }
        response
    }

    /// Colours the whole line, for one that heads those below it.
    pub fn fill(&mut self, color: Color32) {
        self.ui.painter().rect_filled(self.rect, 0.0, color);
    }

    /// Text over the cells, for a line that heads those below it.
    pub fn paint_text(&self, at: egui::Pos2, text: &str, font: FontId, color: Color32) {
        self.ui
            .painter()
            .text(at, Align2::LEFT_CENTER, text, font, color);
    }

    /// Controls at the right end of the line, over the cells.
    pub fn corner<R>(&mut self, width: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
        let rect = Rect::from_min_max(
            pos2(self.rect.right() - width, self.rect.top()),
            self.rect.max - vec2(5.0, 0.0),
        );
        let mut child = self.ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .id_salt((self.index, "corner"))
                .layout(Layout::right_to_left(Align::Center)),
        );
        add(&mut child)
    }

    fn next(&mut self) -> (Rect, bool, usize) {
        let i = self.at;
        self.at += 1;
        let (from, to) = self.edges[i];
        (cell_rect(self.rect, from, to), self.columns[i].right, i)
    }

    pub fn skip(&mut self) {
        self.at += 1;
    }

    /// Any controls in the next cell.
    pub fn cell<R>(&mut self, add: impl FnOnce(&mut Ui) -> R) -> R {
        let (rect, right, i) = self.next();
        let id = (self.index, i);
        let mut child = self.ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .id_salt(id)
                .layout(layout(right)),
        );
        child.shrink_clip_rect(rect.expand2(vec2(4.0, 0.0)));
        add(&mut child)
    }

    pub fn text(&mut self, text: impl Into<RichText>) -> Response {
        let text = text.into();
        self.cell(|ui| ui.add(Label::new(text).truncate()))
    }

    pub fn weak(&mut self, text: impl Into<String>) -> Response {
        let color = self.palette().weak;
        self.text(RichText::new(text).color(color))
    }

    /// Text moved right by its depth in a hierarchy.
    pub fn indented(&mut self, depth: usize, text: impl Into<RichText>) -> Response {
        let text = text.into();
        self.cell(|ui| {
            ui.add_space(depth as f32 * 16.0);
            ui.add(Label::new(text).truncate())
        })
    }

    pub fn link(&mut self, text: &str, name: &str) -> bool {
        self.cell(|ui| link(ui, text, name).clicked())
    }

    /// A figure as delivered. Its exact value is in the tooltip.
    pub fn money(&mut self, look: Look, shown: Decimal, value: Decimal) {
        let p = self.palette();
        let text = look.text(shown, p);
        self.cell(|ui| ui.add(Label::new(text).truncate()))
            .on_hover_text(format!("Exactly {}", exact(value)));
    }

    /// A figure that opens its trace. `name` says what the figure is.
    pub fn figure(&mut self, look: Look, shown: Decimal, value: Decimal, name: &str) -> bool {
        if shown.is_zero() && value.is_zero() {
            self.money(look, shown, value);
            return false;
        }
        let text = look.text(shown, self.palette());
        self.act(text, &format!("Trace {name}"))
            .on_hover_text(format!("Exactly {}. Click to trace it.", exact(value)))
            .clicked()
    }

    /// Text that acts and only shows it under the pointer.
    pub fn act(&mut self, text: RichText, name: &str) -> Response {
        self.cell(|ui| act(ui, text, name))
    }

    /// A bar from the left of the cell, as long as `part` is of `whole`.
    pub fn bar(&mut self, part: Decimal, whole: Decimal, color: Color32) {
        let (rect, ..) = self.next();
        let width = rect.width() * ratio(part, whole);
        let bar = Rect::from_min_size(
            pos2(rect.left(), rect.center().y - theme::BAR / 2.0),
            vec2(width, theme::BAR),
        );
        self.ui.painter().rect_filled(bar, 1.0, color);
    }

    /// A bar either side of the middle, for a change.
    pub fn change_bar(&mut self, delta: Decimal, largest: Decimal) {
        let p = self.palette();
        let (rect, ..) = self.next();
        let middle = rect.center().x;
        let width = rect.width() / 2.0 * ratio(delta, largest);
        let (from, to) = if delta.is_negative() {
            (middle - width, middle)
        } else {
            (middle, middle + width)
        };
        let y = rect.center().y;
        let bar = Rect::from_x_y_ranges(from..=to, y - 5.0..=y + 5.0);
        let painter = self.ui.painter();
        if delta.is_negative() {
            painter.rect_stroke(
                bar,
                0.0,
                Stroke::new(1.0, p.accent),
                egui::StrokeKind::Inside,
            );
        } else {
            painter.rect_filled(bar, 0.0, p.accent);
        }
        painter.vline(middle, rect.y_range(), Stroke::new(1.0, p.line_strong));
    }
}

/// How a figure is written.
#[derive(Clone, Copy)]
pub struct Look {
    pub decimals: u8,
    pub strong: bool,
    pub signed: bool,
    /// Cost that stopped: the reserved colour.
    pub stopped: bool,
}

impl Look {
    pub fn plain(decimals: u8) -> Self {
        Self {
            decimals,
            strong: false,
            signed: false,
            stopped: false,
        }
    }

    pub fn strong(self, strong: bool) -> Self {
        Self { strong, ..self }
    }

    pub fn signed(self) -> Self {
        Self {
            signed: true,
            ..self
        }
    }

    pub fn stopped(self) -> Self {
        Self {
            stopped: true,
            ..self
        }
    }

    pub fn text(self, value: Decimal, p: theme::Palette) -> RichText {
        // A dash for nothing keeps the eye on what is there.
        let (text, color) = if value.is_zero() {
            ("–".to_string(), p.weak)
        } else if self.signed {
            (signed(value, self.decimals), p.ink)
        } else {
            (grouped(value, self.decimals), p.ink)
        };
        let color = if self.stopped && !value.is_zero() {
            p.stopped
        } else {
            color
        };
        RichText::new(text).color(color).font(if self.strong {
            theme::strong()
        } else {
            theme::body()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figures_are_grouped_and_read_back() {
        let d = |s: &str| s.parse::<Decimal>().unwrap();
        assert_eq!(grouped(d("-1234567.5"), 2), "\u{2212}1,234,567.50");
        assert_eq!(grouped(d("999"), 0), "999");
        assert_eq!(signed(d("0.001"), 2), "0.00");
        assert_eq!(signed(d("1000"), 0), "+1,000");
        assert_eq!(percent(d("1"), d("3")), "33.3%");
        assert_eq!(percent(d("1"), d("0")), "–");
        assert_eq!(read_number("\u{2212}1,234.5"), Ok(d("-1234.5")));
        assert!(read_number("1.0000000000001").is_err());
        assert!(read_number("").is_err());
    }
}
