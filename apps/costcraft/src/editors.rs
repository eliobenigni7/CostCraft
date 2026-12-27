//! Form parts for what rules and scenarios are made of.

use std::collections::BTreeMap;

use costcraft_core::*;
use egui::{Button, Label, RichText, ScrollArea, Ui};

use crate::theme::{self, palette};
use crate::widgets::{captioned, choose, exact, link, read_number, read_period, search, weak};

// ---- drafts ----------------------------------------------------------------------------------

/// What a form holds until it is applied.
pub struct Draft<T> {
    /// As it is in the document; `None` for something new.
    pub loaded: Option<T>,
    pub now: T,
}

impl<T: PartialEq> Draft<T> {
    pub fn is_dirty(&self) -> bool {
        self.loaded.as_ref() != Some(&self.now)
    }
}

/// Forms by id. Leaving one and coming back keeps what was typed.
pub struct Drafts<T>(BTreeMap<Id, Draft<T>>);

impl<T> Default for Drafts<T> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<T: PartialEq + Clone> Drafts<T> {
    pub fn add(&mut self, id: Id, now: T) {
        self.0.insert(id, Draft { loaded: None, now });
    }

    /// The form for `id`, brought in line with the document. `None` when it is in neither.
    pub fn open(&mut self, id: &str, current: Option<&T>) -> Option<&mut Draft<T>> {
        if let Some(current) = current {
            let draft = self.0.entry(id.into()).or_insert_with(|| Draft {
                loaded: Some(current.clone()),
                now: current.clone(),
            });
            if draft.loaded.as_ref() != Some(current) {
                if !draft.is_dirty() {
                    draft.now = current.clone();
                }
                draft.loaded = Some(current.clone());
            }
        } else if let Some(draft) = self.0.get_mut(id) {
            if draft.is_dirty() {
                draft.loaded = None;
            } else {
                self.0.remove(id);
            }
        }
        self.0.get_mut(id)
    }

    pub fn discard(&mut self, id: &str) {
        self.0.remove(id);
    }

    pub fn is_dirty(&self, id: &str) -> bool {
        self.0.get(id).is_some_and(Draft::is_dirty)
    }

    pub fn dirty(&self) -> usize {
        self.edited().count()
    }

    pub fn edited(&self) -> impl Iterator<Item = (&Id, &T)> {
        let edited = self.0.iter().filter(|(_, d)| d.is_dirty());
        edited.map(|(id, d)| (id, &d.now))
    }

    /// What was started and is not in the document yet.
    pub fn new_items(&self) -> impl Iterator<Item = &T> {
        self.0
            .values()
            .filter(|d| d.loaded.is_none())
            .map(|d| &d.now)
    }
}

/// An id made from a name that nothing uses yet: `Data centre` becomes `data-centre`.
pub fn new_id(name: &str, taken: impl Fn(&str) -> bool) -> Id {
    let mut slug = String::new();
    for c in fold(name).chars() {
        if c.is_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let mut slug: String = slug.trim_end_matches('-').chars().take(40).collect();
    if slug.is_empty() {
        slug = "new".into();
    }
    if !taken(&slug) {
        return slug;
    }
    (2..)
        .map(|n| format!("{slug}-{n}"))
        .find(|id| !taken(id))
        .expect("numbers do not run out")
}

// ---- typed values ----------------------------------------------------------------------------

/// A text field for a value with a written form. Text that cannot be read stays, with the
/// reason below it, and leaves the value as it was. True when the value changed.
pub fn typed<T: PartialEq>(
    ui: &mut Ui,
    name: &str,
    value: &mut T,
    width: f32,
    show: impl Fn(&T) -> String,
    read: impl Fn(&str) -> Result<T, String>,
) -> bool {
    let id = ui.make_persistent_id(("typed", name));
    let pending = ui.data(|d| d.get_temp::<String>(id));
    let mut text = pending.unwrap_or_else(|| show(value));
    let p = palette(ui);
    let problem = read(&text).err();
    let mut changed = false;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        let edit = egui::TextEdit::singleline(&mut text)
            .id(id.with("edit"))
            .desired_width(width)
            .margin(egui::Margin::symmetric(7, 4))
            .text_color_opt(problem.is_some().then_some(p.error));
        let response = ui.add(edit).accessible_name(name);
        if let Some(problem) = &problem {
            ui.label(RichText::new(problem).font(theme::small()).color(p.error));
        }
        if response.changed() {
            if let Ok(new) = read(&text) {
                changed = *value != new;
                *value = new;
            }
            ui.data_mut(|d| d.insert_temp(id, text.clone()));
        }
        if !response.has_focus() && read(&text).is_ok() {
            ui.data_mut(|d| d.remove_temp::<String>(id));
        }
    });
    changed
}

pub fn number(ui: &mut Ui, name: &str, value: &mut Decimal, width: f32) -> bool {
    typed(ui, name, value, width, |v| exact(*v), read_number)
}

pub fn validity(ui: &mut Ui, valid: &mut Validity) {
    let show = |p: &Option<Period>| p.map_or(String::new(), |p| p.to_string());
    ui.horizontal(|ui| {
        captioned(ui, "First month (empty: always)", |ui| {
            typed(ui, "First month", &mut valid.from, 110.0, show, read_period);
        });
        ui.add_space(8.0);
        captioned(ui, "Last month (empty: no end)", |ui| {
            typed(ui, "Last month", &mut valid.to, 110.0, show, read_period);
        });
    });
}

// ---- choosing objects ------------------------------------------------------------------------

/// The objects of a tier that can hold cost, by name.
pub fn leaves(model: &Model, tier: &str) -> Vec<(Id, String)> {
    let parents = model.parents();
    let mut list: Vec<(Id, String)> = model
        .objects
        .values()
        .filter(|o| o.tier == tier && !parents.contains(o.id.as_str()))
        .map(|o| (o.id.clone(), object_label(o)))
        .collect();
    list.sort_by_key(|(_, name)| fold(name));
    list
}

fn object_label(object: &CostObject) -> String {
    if object.pass_through {
        format!("{} (pass-through)", object.name)
    } else {
        object.name.clone()
    }
}

/// A button that opens a searchable list. True when the choice changed.
pub fn pick(
    ui: &mut Ui,
    name: &str,
    current: &mut Id,
    shown: &str,
    width: f32,
    options: impl FnOnce() -> Vec<(Id, String)>,
) -> bool {
    let p = palette(ui);
    let text = if current.is_empty() {
        RichText::new("Choose…").color(p.weak)
    } else {
        RichText::new(shown)
    };
    let button = ui
        .add(
            Button::new(text)
                .min_size(egui::vec2(width, 0.0))
                .truncate()
                .right_text(""),
        )
        .accessible_name(format!(
            "{name}: {}",
            if shown.is_empty() { "none" } else { shown }
        ));
    let id = button.id.with("search");
    let mut changed = false;
    egui::Popup::menu(&button)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .style(egui::style::StyleModifier::default())
        .show(|ui| {
            ui.set_width(width.max(280.0));
            let mut text = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
            search(ui, "Search", &mut text, width.max(280.0) - 16.0);
            let wanted = fold(&text);
            let list: Vec<(Id, String)> = options()
                .into_iter()
                .filter(|(id, name)| fold(name).contains(&wanted) || fold(id).contains(&wanted))
                .collect();
            ui.data_mut(|d| d.insert_temp(id, text));
            if list.is_empty() {
                weak(ui, "Nothing matches.");
            }
            ScrollArea::vertical()
                .max_height(240.0)
                .auto_shrink([false, true])
                .show_rows(ui, theme::ROW, list.len(), |ui, range| {
                    for (option, name) in &list[range] {
                        let button = Button::selectable(option == current, name)
                            .truncate()
                            .min_size(egui::vec2(ui.available_width(), theme::ROW));
                        if ui.add(button).clicked() {
                            changed = option != current;
                            current.clone_from(option);
                            ui.data_mut(|d| d.remove_temp::<String>(id));
                            ui.close();
                        }
                    }
                });
        });
    changed
}

pub fn pick_object(
    ui: &mut Ui,
    name: &str,
    model: &Model,
    tier: &str,
    current: &mut Id,
    width: f32,
) -> bool {
    let shown = model
        .objects
        .get(current)
        .map_or(current.clone(), object_label);
    pick(ui, name, current, &shown, width, || leaves(model, tier))
}

pub fn dimension_options(model: &Model) -> Vec<(Id, String)> {
    model
        .dimensions
        .iter()
        .map(|d| (d.id.clone(), d.name.clone()))
        .collect()
}

pub fn dimension_name<'a>(model: &'a Model, id: &'a str) -> &'a str {
    model
        .dimensions
        .iter()
        .find(|d| d.id == id)
        .map_or(id, |d| &d.name)
}

// ---- conditions ------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum TestKind {
    In,
    NotIn,
    Contains,
    StartsWith,
    Empty,
    NotEmpty,
}

const TESTS: [(TestKind, &str); 6] = [
    (TestKind::In, "is"),
    (TestKind::NotIn, "is not"),
    (TestKind::Contains, "contains"),
    (TestKind::StartsWith, "starts with"),
    (TestKind::Empty, "is empty"),
    (TestKind::NotEmpty, "is not empty"),
];

fn kind(test: &Test) -> TestKind {
    match test {
        Test::In(_) => TestKind::In,
        Test::NotIn(_) => TestKind::NotIn,
        Test::Contains(_) => TestKind::Contains,
        Test::StartsWith(_) => TestKind::StartsWith,
        Test::Empty => TestKind::Empty,
        Test::NotEmpty => TestKind::NotEmpty,
    }
}

fn values(test: &Test) -> Vec<String> {
    match test {
        Test::In(v) | Test::NotIn(v) => v.clone(),
        Test::Contains(v) | Test::StartsWith(v) => vec![v.clone()],
        Test::Empty | Test::NotEmpty => vec![],
    }
}

/// Another kind of test that keeps the values typed so far.
fn convert(test: &Test, to: TestKind) -> Test {
    let list = values(test);
    let first = || list.first().cloned().unwrap_or_default();
    match to {
        TestKind::In => Test::In(list),
        TestKind::NotIn => Test::NotIn(list),
        TestKind::Contains => Test::Contains(first()),
        TestKind::StartsWith => Test::StartsWith(first()),
        TestKind::Empty => Test::Empty,
        TestKind::NotEmpty => Test::NotEmpty,
    }
}

pub fn condition_words(model: &Model, condition: &Condition) -> String {
    let clause = |c: &Clause| {
        let dimension = dimension_name(model, &c.dimension);
        let (_, verb) = TESTS[TESTS
            .iter()
            .position(|(k, _)| *k == kind(&c.test))
            .expect("every test is listed")];
        let list = values(&c.test);
        let what = match list.as_slice() {
            [] if matches!(c.test, Test::Empty | Test::NotEmpty) => String::new(),
            [] => " nothing yet".into(),
            [one] => format!(" {one}"),
            [one, two] => format!(" {one} or {two}"),
            [one, two, rest @ ..] => format!(" {one}, {two} or {} more", rest.len()),
        };
        format!("{dimension} {verb}{what}")
    };
    condition
        .0
        .iter()
        .map(clause)
        .collect::<Vec<_>>()
        .join(" and ")
}

pub fn condition(ui: &mut Ui, model: &Model, condition: &mut Condition) {
    let p = palette(ui);
    let dimensions = dimension_options(model);
    let mut gone = None;
    for (i, clause) in condition.0.iter_mut().enumerate() {
        ui.push_id(i, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let word = if i == 0 { "Where" } else { "and" };
                ui.add_sized(
                    [38.0, theme::ROW],
                    Label::new(RichText::new(word).color(p.weak)),
                );
                let n = i + 1;
                choose(
                    ui,
                    &format!("Dimension of clause {n}"),
                    &mut clause.dimension,
                    &dimensions,
                    112.0,
                );
                let mut now = kind(&clause.test);
                let tests: Vec<(TestKind, String)> =
                    TESTS.iter().map(|(k, t)| (*k, (*t).to_string())).collect();
                if choose(ui, &format!("Test of clause {n}"), &mut now, &tests, 92.0) {
                    clause.test = convert(&clause.test, now);
                }
                if link(ui, "Remove", &format!("Remove clause {n}")).clicked() {
                    gone = Some(i);
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.add_space(42.0);
                match &mut clause.test {
                    Test::In(list) | Test::NotIn(list) => value_list(ui, i + 1, list),
                    Test::Contains(text) | Test::StartsWith(text) => {
                        crate::widgets::input(
                            ui,
                            &format!("Text of clause {}", i + 1),
                            text,
                            220.0,
                        );
                    }
                    Test::Empty | Test::NotEmpty => {}
                }
            });
        });
    }
    if let Some(i) = gone {
        condition.0.remove(i);
    }
    if let Some((first, _)) = dimensions.first()
        && ui.button("Add a clause").clicked()
    {
        condition.0.push(Clause {
            dimension: first.clone(),
            test: Test::In(vec![]),
        });
    }
}

fn value_list(ui: &mut Ui, clause: usize, list: &mut Vec<String>) {
    let mut gone = None;
    for (i, value) in list.iter().enumerate() {
        let response = ui
            .add(Button::new(value).right_text("×"))
            .accessible_name(format!("Remove value {value}"))
            .on_hover_text("Remove this value");
        if response.clicked() {
            gone = Some(i);
        }
    }
    if let Some(i) = gone {
        list.remove(i);
    }
    let id = ui.make_persistent_id(("new value", clause));
    let mut text = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
    let response = ui
        .add(
            egui::TextEdit::singleline(&mut text)
                .desired_width(130.0)
                .margin(egui::Margin::symmetric(7, 4))
                .hint_text("Add a value"),
        )
        .accessible_name(format!("Add a value to clause {clause}"));
    if response.lost_focus() && !text.trim().is_empty() {
        let value = text.trim().to_string();
        if !list.iter().any(|v| fold(v) == fold(&value)) {
            list.push(value);
        }
        text.clear();
        if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            response.request_focus();
        }
    }
    ui.data_mut(|d| d.insert_temp(id, text));
}

// ---- selections ------------------------------------------------------------------------------

pub fn selection_words(model: &Model, tier: &str, selection: &Selection) -> String {
    let tier_name = model
        .tiers
        .iter()
        .find(|t| t.id == tier)
        .map_or(tier, |t| &t.name);
    let name = |id: &Id| model.objects.get(id).map_or(id.clone(), |o| o.name.clone());
    match selection {
        Selection::All => format!("All {}", tier_name.to_lowercase()),
        Selection::Where(c) if c.0.is_empty() => format!("All {}", tier_name.to_lowercase()),
        Selection::Where(c) => format!("{tier_name} where {}", condition_words(model, c)),
        Selection::Under(id) if id.is_empty() => format!("{tier_name} under …"),
        Selection::Under(id) => format!("Everything under {}", name(id)),
        Selection::List(ids) => match ids.as_slice() {
            [] => format!("No {} yet", tier_name.to_lowercase()),
            [one] => name(one),
            [one, two] => format!("{} and {}", name(one), name(two)),
            [one, rest @ ..] => format!("{} and {} others", name(one), rest.len()),
        },
    }
}

pub fn selection(ui: &mut Ui, name: &str, model: &Model, tier: &str, value: &mut Selection) {
    #[derive(Clone, Copy, PartialEq)]
    enum Kind {
        All,
        List,
        Where,
        Under,
    }
    let mut now = match value {
        Selection::All => Kind::All,
        Selection::List(_) => Kind::List,
        Selection::Where(_) => Kind::Where,
        Selection::Under(_) => Kind::Under,
    };
    let kinds = [
        (Kind::All, "All of the tier".to_string()),
        (Kind::List, "Chosen one by one".to_string()),
        (Kind::Where, "By dimension".to_string()),
        (Kind::Under, "Everything under a parent".to_string()),
    ];
    if choose(ui, name, &mut now, &kinds, 200.0) {
        *value = match now {
            Kind::All => Selection::All,
            Kind::List => Selection::List(vec![]),
            Kind::Where => Selection::Where(Condition::default()),
            Kind::Under => Selection::Under(String::new()),
        };
    }
    match value {
        Selection::All => {
            weak(
                ui,
                "Pass-through objects are left out unless they are chosen one by one.",
            );
        }
        Selection::Where(c) => condition(ui, model, c),
        Selection::Under(id) => {
            let shown = model
                .objects
                .get(id)
                .map_or(String::new(), |o| o.name.clone());
            pick(ui, &format!("{name}, parent"), id, &shown, 260.0, || {
                let parents = model.parents();
                model
                    .objects
                    .values()
                    .filter(|o| o.tier == tier && parents.contains(o.id.as_str()))
                    .map(|o| (o.id.clone(), o.name.clone()))
                    .collect()
            });
        }
        Selection::List(ids) => check_list(ui, name, &leaves(model, tier), ids),
    }
}

/// Tick boxes for a long list, with a search field.
fn check_list(ui: &mut Ui, name: &str, options: &[(Id, String)], ids: &mut Vec<Id>) {
    let id = ui.make_persistent_id((name, "search"));
    let mut text = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
    ui.horizontal(|ui| {
        search(
            ui,
            &format!("Search {}", name.to_lowercase()),
            &mut text,
            200.0,
        );
        weak(ui, format!("{} chosen", ids.len()));
    });
    let wanted = fold(&text);
    ui.data_mut(|d| d.insert_temp(id, text));
    let list: Vec<&(Id, String)> = options
        .iter()
        .filter(|(id, label)| fold(label).contains(&wanted) || fold(id).contains(&wanted))
        .collect();
    ScrollArea::vertical()
        .id_salt((name, "list"))
        .max_height(150.0)
        .auto_shrink([false, true])
        .show_rows(ui, theme::ROW, list.len(), |ui, range| {
            for (id, label) in &list[range] {
                let mut on = ids.contains(id);
                if ui.checkbox(&mut on, label).changed() {
                    if on {
                        ids.push(id.clone());
                    } else {
                        ids.retain(|x| x != id);
                    }
                }
            }
        });
}

/// Targets with a percentage or an amount each.
pub fn portions(ui: &mut Ui, model: &Model, tier: &str, unit: &str, list: &mut Vec<Portion>) {
    let mut gone = None;
    for (i, portion) in list.iter_mut().enumerate() {
        ui.push_id(i, |ui| {
            ui.horizontal(|ui| {
                let n = i + 1;
                pick_object(
                    ui,
                    &format!("Target {n}"),
                    model,
                    tier,
                    &mut portion.object,
                    210.0,
                );
                number(ui, &format!("Value {n}"), &mut portion.value, 90.0);
                weak(ui, unit);
                if link(ui, "Remove", &format!("Remove target {n}")).clicked() {
                    gone = Some(i);
                }
            });
        });
    }
    if let Some(i) = gone {
        list.remove(i);
    }
    ui.horizontal(|ui| {
        if ui.button("Add a target").clicked() {
            list.push(Portion {
                object: String::new(),
                value: Decimal::ZERO,
            });
        }
        let total: Decimal = list.iter().map(|p| p.value).sum();
        weak(ui, format!("{} {unit} in all", exact(total)));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_come_from_names() {
        assert_eq!(
            new_id("Data centre, Milan ", |_| false),
            "data-centre-milan"
        );
        assert_eq!(new_id("CRM", |id| id == "crm"), "crm-2");
        assert_eq!(new_id("…", |_| false), "new");
    }

    #[test]
    fn a_draft_follows_the_document_until_it_is_edited() {
        let mut drafts = Drafts::default();
        assert_eq!(drafts.open("a", Some(&1)).unwrap().now, 1);
        assert_eq!(drafts.open("a", Some(&2)).unwrap().now, 2);
        drafts.open("a", Some(&2)).unwrap().now = 5;
        assert_eq!(drafts.open("a", Some(&3)).unwrap().now, 5);
        assert_eq!(drafts.dirty(), 1);
        assert_eq!(drafts.open("a", Some(&5)).unwrap().loaded, Some(5));
        assert_eq!(drafts.dirty(), 0);
        assert!(drafts.open("a", None).is_none());
    }
}
