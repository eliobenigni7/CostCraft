//! The whole model as one picture: columns are tiers, the width of a band is money, and what
//! stops drops off where it stopped. The same moves are available as a table.

use std::collections::{BTreeMap, HashMap};

use costcraft_core::*;
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Color32, Mesh, Painter, Pos2, Rect, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui,
    WidgetInfo, accesskit::Role, pos2, vec2,
};

use crate::app::{Action, Cx, Page};
use crate::jobs::Memo;
use crate::results::{Results, Stage, View};
use crate::theme::{self, Palette, palette};
use crate::widgets::{
    Look, Table, bold, choose, focus_ring, grouped, hatch, num, page_title, percent, search, tabs,
    wide,
};

/// Width of a cost object's bar.
const BAR: f32 = 11.0;
/// Least height of a line of text beside a bar.
const LABEL: f32 = 17.0;
const GAP: f32 = 5.0;
/// Room for the names of the last tier.
const TAIL: f32 = 194.0;
const HEAD: f32 = 40.0;
/// How much wider a tier gets for each further place of its peers.
const PEERS: f32 = 0.74;

#[derive(Clone, Copy, PartialEq, Default)]
enum Shown {
    #[default]
    Picture,
    Table,
}

pub struct FlowPage {
    shown: Shown,
    /// Objects below this part of the ledger total are drawn together, in thousandths.
    threshold: u32,
    zoom: f32,
    graph: Memo<((Stage, View), u32), Graph>,
    selected: Option<Who>,
    filter: String,
    table: Memo<((Stage, View), String), Vec<TableRow>>,
}

impl Default for FlowPage {
    fn default() -> Self {
        Self {
            shown: Shown::default(),
            threshold: 10,
            zoom: 1.0,
            graph: Memo::default(),
            selected: None,
            filter: String::new(),
            table: Memo::default(),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
enum Who {
    Ledger,
    Object(Id),
    /// Small objects of one place in a tier.
    Others {
        tier: usize,
        rank: usize,
        pass_through: bool,
    },
    /// What stopped in a column: 0 is the ledger.
    Stopped(usize),
}

struct Node {
    who: Who,
    column: usize,
    /// Peers that receive from peers stand further right within their tier.
    rank: usize,
    name: String,
    pass_through: bool,
    amount: Decimal,
    /// Sizes of what arrives and leaves, for drawing only.
    left: f64,
    right: f64,
}

struct Band {
    from: usize,
    to: usize,
    amount: Decimal,
    size: f64,
}

/// What to draw, before anything has a place on screen.
struct Graph {
    nodes: Vec<Node>,
    bands: Vec<Band>,
    /// For each column, how many places it has side by side.
    ranks: Vec<usize>,
    titles: Vec<(String, String)>,
}

enum TableRow {
    /// Title, sum as shown and exact sum.
    Head(String, Decimal, Decimal),
    Move {
        from: Option<Id>,
        from_name: String,
        to: Id,
        to_name: String,
        amount: Decimal,
        shown: Decimal,
    },
    Stopped {
        at: usize,
        shown: Decimal,
    },
}

impl FlowPage {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let results = cx.results.expect("checked by the shell").clone();
        page_title(
            ui,
            "Flow",
            &format!(
                "How {} {} of {} moves through the tiers. The width of a band is its amount.",
                grouped(results.total, results.decimals()),
                cx.currency(),
                cx.view.period_label()
            ),
        );
        tabs(
            ui,
            &mut self.shown,
            &[(Shown::Picture, "Picture"), (Shown::Table, "Table")],
        );
        match self.shown {
            Shown::Picture => self.picture(ui, cx, &results),
            Shown::Table => self.table(ui, cx, &results),
        }
    }

    fn picture(&mut self, ui: &mut Ui, cx: &mut Cx, results: &Results) {
        ui.horizontal(|ui| {
            let options = [
                (0, "Show every cost object"),
                (2, "Group below 0.2%"),
                (5, "Group below 0.5%"),
                (10, "Group below 1%"),
                (20, "Group below 2%"),
                (50, "Group below 5%"),
            ]
            .map(|(v, t)| (v, t.to_string()));
            choose(
                ui,
                "Group small cost objects",
                &mut self.threshold,
                &options,
                176.0,
            );
            if ui.button("Shorter").clicked() {
                self.zoom = (self.zoom / 1.4).max(1.0);
            }
            if ui.button("Taller").clicked() {
                self.zoom = (self.zoom * 1.4).min(12.0);
            }
            legend(ui);
        });
        let threshold = self.threshold;
        let graph = self.graph.get((results.key.clone(), threshold), || {
            build(results, threshold)
        });
        let view = ui.available_size();
        let output = ScrollArea::both()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let width = view.x.max(130.0 * graph.titles.len() as f32 + TAIL);
                let size = vec2(width, view.y * self.zoom);
                draw(ui, cx, results, graph, size, &mut self.selected);
            });
        // Ctrl and the wheel, or a pinch, make the picture taller.
        if ui.rect_contains_pointer(output.inner_rect) {
            let by = ui.input(|i| i.zoom_delta());
            self.zoom = (self.zoom * by).clamp(1.0, 12.0);
        }
    }

    fn table(&mut self, ui: &mut Ui, cx: &mut Cx, results: &Results) {
        search(ui, "Filter by cost object", &mut self.filter, 240.0);
        ui.add_space(4.0);
        let filter = &self.filter;
        let rows = self.table.get((results.key.clone(), filter.clone()), || {
            table_rows(results, filter)
        });
        let decimals = results.decimals();
        let mut traced = None;
        Table::new(
            "moves",
            vec![
                wide("From", 220.0),
                wide("To", 220.0),
                num("Amount", 130.0),
                num("Of ledger", 80.0),
            ],
        )
        .show(ui, rows.len(), |row, i| match &rows[i] {
            TableRow::Head(title, shown, amount) => {
                let p = row.palette();
                row.fill(p.frame);
                row.text(bold(title));
                row.skip();
                let look = Look::plain(decimals).strong(true);
                row.money(look, *shown, *amount);
                row.text(percent(*amount, results.total));
            }
            TableRow::Move {
                from,
                from_name,
                to,
                to_name,
                amount,
                shown,
            } => {
                row.text(from_name);
                row.text(to_name);
                let name = format!("{from_name} to {to_name}");
                if row.figure(Look::plain(decimals), *shown, *amount, &name) {
                    traced = Some(match from {
                        Some(from) => TraceTarget::Move {
                            from: from.clone(),
                            to: to.clone(),
                        },
                        None => TraceTarget::Arrived(to.clone()),
                    });
                }
                row.weak(percent(*amount, results.total));
            }
            TableRow::Stopped { at, shown } => {
                let line = &results.unallocated[*at];
                let color = row.palette().stopped;
                row.text(&line.object_name);
                let reason = format!("Unallocated: {}", line.reason.label());
                row.text(RichText::new(reason).color(color));
                let name = format!("{} at {}", line.reason.label(), line.object_name);
                if row.figure(Look::plain(decimals).stopped(), *shown, line.amount, &name) {
                    traced = Some(super::unallocated::target(line));
                }
                row.weak(percent(line.amount, results.total));
            }
        });
        if let Some(target) = traced {
            cx.trace(target);
        }
    }
}

fn legend(ui: &mut Ui) {
    let p = palette(ui);
    ui.add_space(10.0);
    let mut item = |name: &str, draw: &dyn Fn(&Ui, Rect)| {
        let (rect, _) = ui.allocate_exact_size(vec2(12.0, 13.0), Sense::hover());
        draw(ui, rect);
        ui.label(RichText::new(name).color(p.weak));
    };
    item("Cost object", &|ui, r| {
        ui.painter().rect_filled(r, 0.0, p.accent);
    });
    item("Pass-through", &|ui, r| pass_bar(ui, r, p));
    item("Credit", &|ui, r| {
        ui.painter()
            .rect_stroke(r, 0.0, Stroke::new(1.5, p.accent), StrokeKind::Inside);
    });
    item("Unallocated", &|ui, r| {
        ui.painter().rect_filled(r, 0.0, p.stopped);
    });
}

fn pass_bar(ui: &Ui, r: Rect, p: Palette) {
    ui.painter().rect_filled(r, 0.0, p.surface);
    hatch(ui, r, p.accent);
    ui.painter()
        .rect_stroke(r, 0.0, Stroke::new(1.0, p.accent), StrokeKind::Inside);
}

// ---- what to draw ----------------------------------------------------------------------------

/// How far an object is from peers that only give, along the longest path.
fn ranks(results: &Results, tier_of: &HashMap<&str, usize>) -> HashMap<Id, usize> {
    let peers: Vec<(&Id, &Id)> = results
        .moves
        .iter()
        .filter_map(|m| Some((m.from.as_ref()?, &m.to)))
        .filter(|(a, b)| tier_of.get(a.as_str()) == tier_of.get(b.as_str()))
        .collect();
    let mut rank: HashMap<Id, usize> = HashMap::new();
    // Peers never loop within a month, but rules may differ between months: hence the limit.
    for _ in 0..8 {
        let mut changed = false;
        for (from, to) in &peers {
            let next = rank.get(*from).copied().unwrap_or(0) + 1;
            let now = rank.entry((*to).clone()).or_default();
            if *now < next {
                *now = next;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    rank.values_mut().for_each(|r| *r = (*r).min(3));
    rank
}

fn build(results: &Results, threshold: u32) -> Graph {
    let model = &results.model;
    let size = |d: Decimal| d.abs().to_f64();
    let least = size(results.total) * f64::from(threshold) / 1000.0;
    // ponytail: an object that changed tier within a range is drawn in its newest tier; key
    // nodes by tier as well if that turns out to matter.
    let mut object_of: HashMap<&str, (usize, bool)> = HashMap::new();
    for run in &results.runs {
        for object in run.model.objects.values() {
            if let Some(t) = model.tier_index(&object.tier) {
                object_of.insert(&object.id, (t, object.pass_through));
            }
        }
    }
    let tier_of = object_of.iter().map(|(id, (t, _))| (*id, *t)).collect();
    let rank = ranks(results, &tier_of);

    // Which objects stand alone.
    let mut groups: BTreeMap<Who, Vec<&Id>> = BTreeMap::new();
    for (id, cost) in &results.costs {
        let Some((tier, pass_through)) = object_of.get(id.as_str()).copied() else {
            continue;
        };
        let parts = [
            cost.arrived,
            cost.from_peers,
            cost.to_peers,
            cost.passed_on,
            cost.unallocated,
        ];
        let through = parts.iter().map(|d| size(*d)).fold(0.0, f64::max);
        if through == 0.0 {
            continue;
        }
        let who = if through >= least {
            Who::Object(id.clone())
        } else {
            Who::Others {
                tier,
                rank: rank.get(id).copied().unwrap_or(0),
                pass_through,
            }
        };
        groups.entry(who).or_default().push(id);
    }
    let node = |who, column, name: String, amount| Node {
        who,
        column,
        rank: 0,
        name,
        pass_through: false,
        amount,
        left: 0.0,
        right: 0.0,
    };
    let mut nodes = vec![node(Who::Ledger, 0, "Ledger total".into(), results.total)];
    let mut node_of: HashMap<&Id, usize> = HashMap::new();
    for (who, ids) in groups {
        let (tier, pass_through) = object_of[ids[0].as_str()];
        let (who, name) = match ids.as_slice() {
            [one] => (
                Who::Object((*one).clone()),
                results.object_name(one).to_string(),
            ),
            _ if pass_through => (who, format!("{} pass-through objects", ids.len())),
            _ => (who, format!("{} others", ids.len())),
        };
        for id in &ids {
            node_of.insert(id, nodes.len());
        }
        let amount = ids.iter().map(|id| results.costs[*id].net()).sum();
        nodes.push(Node {
            rank: rank.get(ids[0]).copied().unwrap_or(0),
            pass_through,
            ..node(who, tier + 1, name, amount)
        });
    }

    let mut sums: BTreeMap<(usize, usize), Decimal> = BTreeMap::new();
    for m in &results.moves {
        let from = match &m.from {
            None => Some(0),
            Some(id) => node_of.get(id).copied(),
        };
        if let (Some(from), Some(to)) = (from, node_of.get(&m.to).copied())
            && from != to
        {
            *sums.entry((from, to)).or_default() += m.amount;
        }
    }
    let mut stops: BTreeMap<usize, usize> = BTreeMap::new();
    for line in &results.unallocated {
        let from = match &line.object {
            None => Some(0),
            Some(id) => node_of.get(id).copied(),
        };
        let Some(from) = from else { continue };
        let column = nodes[from].column;
        let to = *stops.entry(column).or_insert_with(|| {
            nodes.push(node(
                Who::Stopped(column),
                column,
                "Unallocated".into(),
                Decimal::ZERO,
            ));
            nodes.len() - 1
        });
        nodes[to].amount += line.amount;
        *sums.entry((from, to)).or_default() += line.amount;
    }
    let bands: Vec<Band> = sums
        .into_iter()
        .filter(|(_, amount)| !amount.is_zero())
        .map(|((from, to), amount)| Band {
            from,
            to,
            amount,
            size: size(amount),
        })
        .collect();
    for band in &bands {
        nodes[band.from].right += band.size;
        nodes[band.to].left += band.size;
    }
    let mut ranks = vec![1; model.tiers.len() + 1];
    for node in &nodes {
        ranks[node.column] = ranks[node.column].max(node.rank + 1);
    }
    let mut titles = vec![("Ledger".to_string(), String::new())];
    titles.extend(results.reconciliation[1..].iter().map(|row| {
        let arrived = format!("{} arrived", percent(row.arrived, results.total));
        (row.name.clone(), arrived)
    }));
    Graph {
        nodes,
        bands,
        ranks,
        titles,
    }
}

// ---- where to draw it ------------------------------------------------------------------------

struct Placed {
    bars: Vec<Rect>,
    /// The width there is for the label right of each bar.
    label: Vec<f32>,
    /// Top at the source, top at the target, height.
    bands: Vec<(f32, f32, f32)>,
    columns: Vec<f32>,
    height: f32,
}

fn is_stop(node: &Node) -> bool {
    matches!(node.who, Who::Stopped(_))
}

fn tall(node: &Node, scale: f64) -> f32 {
    ((node.left.max(node.right) * scale) as f32).max(1.5)
}

/// The largest scale at which every column fits the room.
fn fitting_scale(graph: &Graph, stacks: &BTreeMap<(usize, usize), Vec<usize>>, room: f32) -> f64 {
    let content = |scale: f64| -> f32 {
        let stack = |((column, _), list): (&(usize, usize), &Vec<usize>)| -> f32 {
            let objects: f32 = list
                .iter()
                .map(|i| tall(&graph.nodes[*i], scale).max(LABEL) + GAP)
                .sum();
            let stopped: f32 = graph
                .nodes
                .iter()
                .filter(|n| n.who == Who::Stopped(*column))
                .map(|n| tall(n, scale).max(LABEL * 2.0) + 14.0)
                .sum();
            objects + stopped
        };
        stacks.iter().map(stack).fold(0.0, f32::max)
    };
    let whole = graph
        .nodes
        .iter()
        .map(|n| n.left.max(n.right))
        .fold(f64::MIN_POSITIVE, f64::max);
    // When the names alone fill the room, the picture scrolls instead.
    if content(0.0) > room * 0.8 {
        return f64::from(room) * 0.5 / whole;
    }
    let (mut low, mut high) = (0.0, f64::from(room) / whole);
    for _ in 0..30 {
        let middle = (low + high) / 2.0;
        if content(middle) <= room {
            low = middle;
        } else {
            high = middle;
        }
    }
    low
}

fn place(graph: &Graph, size: egui::Vec2) -> Placed {
    let columns = graph.titles.len();
    let extra = |c: usize| PEERS * (graph.ranks[c] - 1) as f32;
    let parts = (columns - 1) as f32 + (0..columns).map(extra).sum::<f32>();
    let pitch = (size.x - TAIL - BAR) / parts.max(1.0);
    let mut starts = Vec::with_capacity(columns);
    let mut x = 0.0;
    for c in 0..columns {
        starts.push(x);
        x += pitch * (1.0 + extra(c));
    }
    let node_x = |n: &Node| {
        let shift = if is_stop(n) {
            pitch * extra(n.column) + (pitch * 0.42).min(110.0)
        } else {
            n.rank as f32 * PEERS * pitch
        };
        starts[n.column] + shift
    };

    // Nodes that share an x. What stopped goes below all of a column's.
    let mut stacks: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for (i, node) in graph.nodes.iter().enumerate() {
        if !is_stop(node) {
            stacks.entry((node.column, node.rank)).or_default().push(i);
        }
    }
    let scale = fitting_scale(graph, &stacks, size.y - HEAD - 8.0);

    // Each stack in the order of where its cost comes from, to keep bands from crossing.
    let mut bars = vec![Rect::NOTHING; graph.nodes.len()];
    let mut bottom = vec![HEAD; columns];
    for ((column, _), list) in &stacks {
        let origin = |i: usize| -> f64 {
            let (mut sum, mut weight) = (0.0, 0.0);
            for b in graph.bands.iter().filter(|b| b.to == i) {
                sum += f64::from(bars[b.from].center().y) * b.size;
                weight += b.size;
            }
            // Nearly the same origin counts as the same, so that size decides.
            if weight > 0.0 {
                (sum / weight / 12.0).round()
            } else {
                0.0
            }
        };
        let mut keyed: Vec<(u8, f64, f64, usize)> = list
            .iter()
            .map(|i| {
                let node = &graph.nodes[*i];
                let group = match node.who {
                    _ if node.pass_through => 2,
                    Who::Others { .. } => 1,
                    _ => 0,
                };
                (group, origin(*i), -node.left.max(node.right), *i)
            })
            .collect();
        keyed.sort_by(|a, b| {
            (a.0.cmp(&b.0))
                .then(a.1.total_cmp(&b.1))
                .then(a.2.total_cmp(&b.2))
                .then(a.3.cmp(&b.3))
        });
        let mut y = HEAD;
        for (.., i) in keyed {
            let node = &graph.nodes[i];
            let h = tall(node, scale);
            let slot = h.max(LABEL);
            let top = y + (slot - h) / 2.0;
            bars[i] = Rect::from_min_size(pos2(node_x(node), top), vec2(BAR, h));
            y += slot + GAP;
        }
        bottom[*column] = bottom[*column].max(y);
    }
    for (i, node) in graph.nodes.iter().enumerate().filter(|(_, n)| is_stop(n)) {
        let top = bottom[node.column] + 9.0;
        let size = vec2(BAR, tall(node, scale));
        bars[i] = Rect::from_min_size(pos2(node_x(node), top), size);
    }
    let label = bars
        .iter()
        .map(|bar| {
            let next = graph
                .nodes
                .iter()
                .zip(&bars)
                .filter(|(n, b)| !is_stop(n) && b.left() > bar.left() + 1.0)
                .map(|(_, b)| b.left())
                .fold(size.x, f32::min);
            next - bar.right() - 12.0
        })
        .collect();

    // Bands leave and arrive in the order of the other end; what stops leaves last.
    let mut bands = vec![(0.0, 0.0, 0.0); graph.bands.len()];
    let mut order: Vec<usize> = (0..graph.bands.len()).collect();
    order.sort_by(|a, b| {
        let to = |i: &usize| graph.bands[*i].to;
        let stop = |i: &usize| is_stop(&graph.nodes[to(i)]);
        (stop(a).cmp(&stop(b))).then(bars[to(a)].top().total_cmp(&bars[to(b)].top()))
    });
    let mut used = vec![0.0; graph.nodes.len()];
    for i in &order {
        let b = &graph.bands[*i];
        let h = (b.size * scale) as f32;
        (bands[*i].0, bands[*i].2) = (bars[b.from].top() + used[b.from], h);
        used[b.from] += h;
    }
    order.sort_by(|a, b| {
        let from = |i: &usize| bars[graph.bands[*i].from].top();
        from(a).total_cmp(&from(b))
    });
    let mut used = vec![0.0; graph.nodes.len()];
    for i in &order {
        let to = graph.bands[*i].to;
        bands[*i].1 = bars[to].top() + used[to];
        used[to] += bands[*i].2;
    }
    let lowest = |(bar, node): (&Rect, &Node)| {
        let text = if is_stop(node) { LABEL * 2.0 } else { 0.0 };
        bar.bottom().max(bar.top() + text)
    };
    let height = bars
        .iter()
        .zip(&graph.nodes)
        .map(lowest)
        .fold(size.y - 4.0, f32::max);
    Placed {
        bars,
        label,
        bands,
        columns: starts,
        height,
    }
}

// ---- drawing ---------------------------------------------------------------------------------

struct Ribbon {
    x: (f32, f32),
    y: (f32, f32),
    h: f32,
}

impl Ribbon {
    fn top(&self, x: f32) -> f32 {
        let t = ((x - self.x.0) / (self.x.1 - self.x.0)).clamp(0.0, 1.0);
        self.y.0 + (self.y.1 - self.y.0) * t * t * (3.0 - 2.0 * t)
    }

    fn contains(&self, at: Pos2) -> bool {
        let slack = (3.0 - self.h / 2.0).max(0.0);
        let top = self.top(at.x);
        self.x.0 < at.x && at.x < self.x.1 && top - slack <= at.y && at.y <= top + self.h + slack
    }

    fn draw(&self, painter: &Painter, color: Color32, outline: bool) {
        let steps = 28;
        let mut mesh = Mesh::default();
        let (mut upper, mut lower) = (vec![], vec![]);
        for i in 0..=steps {
            let x = egui::lerp(self.x.0..=self.x.1, i as f32 / steps as f32);
            let y = self.top(x);
            upper.push(pos2(x, y));
            lower.push(pos2(x, y + self.h));
            mesh.colored_vertex(pos2(x, y), color);
            mesh.colored_vertex(pos2(x, y + self.h), color);
            if i > 0 {
                let v = 2 * i as u32;
                mesh.add_triangle(v - 2, v - 1, v);
                mesh.add_triangle(v - 1, v, v + 1);
            }
        }
        if !outline && self.h >= 1.0 {
            painter.add(Shape::mesh(mesh));
        }
        // Meshes have hard edges: a thin line along both smooths them.
        let edge = Stroke::new(if outline { 1.2 } else { 0.7 }, color);
        painter.add(Shape::line(upper, edge));
        painter.add(Shape::line(lower, edge));
    }
}

/// Everything upstream and downstream of a node or band.
fn related(graph: &Graph, node: Option<usize>, band: Option<usize>) -> (Vec<bool>, Vec<bool>) {
    let mut nodes = vec![false; graph.nodes.len()];
    let mut bands = vec![false; graph.bands.len()];
    let mut ends = [node, node];
    if let Some(b) = band {
        bands[b] = true;
        ends = [Some(graph.bands[b].from), Some(graph.bands[b].to)];
    }
    for (start, upstream) in ends.into_iter().zip([true, false]) {
        let mut todo: Vec<usize> = start.into_iter().collect();
        let mut seen = vec![false; graph.nodes.len()];
        while let Some(n) = todo.pop() {
            if std::mem::replace(&mut seen[n], true) {
                continue;
            }
            nodes[n] = true;
            for (i, b) in graph.bands.iter().enumerate() {
                let (here, there) = if upstream {
                    (b.to, b.from)
                } else {
                    (b.from, b.to)
                };
                if here == n {
                    bands[i] = true;
                    todo.push(there);
                }
            }
        }
    }
    (nodes, bands)
}

fn draw(
    ui: &mut Ui,
    cx: &mut Cx,
    results: &Results,
    graph: &Graph,
    size: egui::Vec2,
    selected: &mut Option<Who>,
) {
    let p = palette(ui);
    let decimals = results.decimals();
    let currency = &results.model.settings.currency;
    let placed = place(graph, size);
    let (area, background) = ui.allocate_exact_size(vec2(size.x, placed.height), Sense::click());
    let origin = area.min.to_vec2();
    let bars: Vec<Rect> = placed.bars.iter().map(|b| b.translate(origin)).collect();
    let ribbons: Vec<Ribbon> = graph
        .bands
        .iter()
        .zip(&placed.bands)
        .map(|(b, (from, to, h))| Ribbon {
            x: (bars[b.from].right(), bars[b.to].left()),
            y: (from + origin.y, to + origin.y),
            h: *h,
        })
        .collect();

    // Bars answer the pointer and the keyboard, bands only the pointer.
    let responses: Vec<egui::Response> = graph
        .nodes
        .iter()
        .enumerate()
        .map(|(i, node)| {
            let label = Rect::from_min_size(
                pos2(bars[i].right(), bars[i].center().y - LABEL / 2.0),
                vec2(placed.label[i].min(90.0), LABEL),
            );
            let hit = bars[i].expand2(vec2(3.0, 1.0)).union(label);
            let response =
                ui.interact(hit, ui.scope_id().with(("flow", &node.who)), Sense::click());
            let name = format!("{} {}", node.name, grouped(node.amount, decimals));
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
            response
        })
        .collect();
    let over = responses.iter().position(egui::Response::hovered);
    let focused = responses.iter().position(egui::Response::has_focus);
    let mut clicked = responses.iter().position(egui::Response::clicked);
    // The band on top was drawn last.
    let over_band = background
        .hover_pos()
        .filter(|_| over.is_none())
        .and_then(|at| ribbons.iter().rposition(|r| r.contains(at)));
    let held = selected
        .as_ref()
        .and_then(|who| graph.nodes.iter().position(|n| n.who == *who));
    let node = over.or(focused).or(held).filter(|_| over_band.is_none());
    let lit = (node.is_some() || over_band.is_some()).then(|| related(graph, node, over_band));

    let painter = ui.painter().clone();
    for pass in [false, true] {
        for (i, band) in graph.bands.iter().enumerate() {
            let on = lit.as_ref().is_some_and(|(_, bands)| bands[i]);
            if on != pass {
                continue;
            }
            let color = match (is_stop(&graph.nodes[band.to]), on) {
                (true, true) => p.stopped.gamma_multiply(0.75),
                (true, false) => p.stopped.gamma_multiply(0.45),
                (false, true) => p.accent.gamma_multiply(0.55),
                (false, false) => p.band.gamma_multiply(0.8),
            };
            let dim = if lit.is_some() && !on { 0.4 } else { 1.0 };
            let credit = band.amount.is_negative();
            ribbons[i].draw(&painter, color.gamma_multiply(dim), credit);
        }
    }
    for ((name, note), x) in graph.titles.iter().zip(&placed.columns) {
        let at = area.min + vec2(*x, 6.0);
        line(&painter, at, name, theme::display(14.0), p.ink, 200.0);
        let below = at + vec2(0.0, 16.0);
        line(&painter, below, note, theme::small(), p.weak, 200.0);
    }
    for (i, node) in graph.nodes.iter().enumerate() {
        let bar = bars[i];
        let faded = lit.as_ref().is_some_and(|(nodes, _)| !nodes[i]);
        let fade = |c: Color32| if faded { c.gamma_multiply(0.35) } else { c };
        let color = fade(if is_stop(node) { p.stopped } else { p.accent });
        if node.amount.is_negative() {
            painter.rect_filled(bar, 0.0, p.surface);
            painter.rect_stroke(bar, 0.0, Stroke::new(1.5, color), StrokeKind::Inside);
        } else if node.pass_through && !faded {
            pass_bar(ui, bar, p);
        } else {
            painter.rect_filled(bar, 0.0, color);
        }
        label(&painter, node, bar, placed.label[i], fade, p);
        focus_ring(ui, &responses[i]);
    }

    for (node, response) in graph.nodes.iter().zip(responses) {
        response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_ui(|ui| {
                ui.label(bold(&node.name));
                ui.label(format!(
                    "{} {currency}, {} of the ledger total",
                    grouped(node.amount, decimals),
                    percent(node.amount, results.total)
                ));
                let action = match &node.who {
                    Who::Ledger => "Click for the ledger lines",
                    Who::Object(_) => "Click to trace it",
                    Who::Others { .. } => "Click for all of them in a table",
                    Who::Stopped(_) => "Click for the reasons",
                };
                ui.label(RichText::new(action).color(p.weak));
            });
    }
    if let Some(i) = over_band {
        let band = &graph.bands[i];
        let (from, to) = (&graph.nodes[band.from], &graph.nodes[band.to]);
        let target = match (&from.who, &to.who) {
            (Who::Object(a), Who::Object(b)) => Some(TraceTarget::Move {
                from: a.clone(),
                to: b.clone(),
            }),
            (Who::Ledger, Who::Object(b)) => Some(TraceTarget::Arrived(b.clone())),
            _ => None,
        };
        let was_clicked = background.clicked();
        background
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_ui_at_pointer(|ui| {
                ui.label(bold(format!("{} → {}", from.name, to.name)));
                ui.label(format!("{} {currency}", grouped(band.amount, decimals)));
                if target.is_some() {
                    ui.label(RichText::new("Click to trace it").color(p.weak));
                }
            });
        if was_clicked {
            match target {
                Some(target) => cx.trace(target),
                None => clicked = Some(band.to),
            }
        }
    } else if background.clicked() {
        *selected = None;
    }
    if let Some(i) = clicked {
        let node = &graph.nodes[i];
        *selected = Some(node.who.clone());
        cx.act(match &node.who {
            Who::Ledger => Action::Go(Page::Ledger),
            Who::Object(id) => Action::Trace(TraceTarget::Object(id.clone())),
            Who::Others { tier, .. } => Action::TierTable(results.model.tiers[*tier].id.clone()),
            Who::Stopped(_) => Action::Go(Page::Unallocated),
        });
    }
}

/// Name and amount beside a bar: on two lines when it is tall enough.
fn label(
    painter: &Painter,
    node: &Node,
    bar: Rect,
    width: f32,
    fade: impl Fn(Color32) -> Color32,
    p: Palette,
) {
    let stop = is_stop(node);
    let x = bar.right() + 6.0;
    let amount = grouped(node.amount, 0);
    // Words stand on bands of cost, where only the ink is dark enough; the mark has the colour.
    let ink = fade(p.ink);
    if bar.height() >= 2.0 * LABEL || stop {
        let top = if stop {
            bar.top() - 1.0
        } else {
            bar.center().y - LABEL
        };
        line(
            painter,
            pos2(x, top),
            &node.name,
            theme::strong(),
            ink,
            width,
        );
        let below = pos2(x, top + LABEL - 1.0);
        line(painter, below, &amount, theme::small(), ink, width);
    } else {
        let top = bar.center().y - LABEL / 2.0;
        let room = (width - 6.0 * amount.len() as f32 - 8.0).max(width * 0.45);
        let used = line(painter, pos2(x, top), &node.name, theme::body(), ink, room);
        let beside = pos2(x + used + 7.0, top + 1.0);
        line(
            painter,
            beside,
            &amount,
            theme::small(),
            ink,
            width - used - 7.0,
        );
    }
}

/// One line of text, cut with an ellipsis. Returns its width.
fn line(
    painter: &Painter,
    at: Pos2,
    text: &str,
    font: egui::FontId,
    color: Color32,
    width: f32,
) -> f32 {
    if width < 14.0 || text.is_empty() {
        return 0.0;
    }
    let mut job = LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap = TextWrapping::truncate_at_width(width);
    let galley = painter.layout_job(job);
    let used = galley.size().x;
    painter.galley(at, galley, color);
    used
}

// ---- the table -------------------------------------------------------------------------------

fn table_rows(results: &Results, filter: &str) -> Vec<TableRow> {
    let wanted = fold(filter);
    let decimals = results.decimals();
    let column = |id: &str| {
        results
            .runs
            .iter()
            .rev()
            .find_map(|r| r.model.objects.get(id))
            .and_then(|o| results.model.tier_index(&o.tier))
            .map_or(0, |i| i + 1)
    };
    let mut blocks: BTreeMap<(usize, usize), Vec<&MoveRow>> = BTreeMap::new();
    for m in &results.moves {
        let from = m.from.as_deref().map_or(0, column);
        blocks.entry((column(&m.to), from)).or_default().push(m);
    }
    let name = |i: usize| match i {
        0 => "Ledger".to_string(),
        i => results.model.tiers[i - 1].name.clone(),
    };
    let mut out = Vec::new();
    for ((to, from), mut list) in blocks {
        list.sort_by_key(|m| std::cmp::Reverse(m.amount.abs()));
        let title = if from == to {
            format!("Between {}", name(to).to_lowercase())
        } else {
            format!("{} → {}", name(from), name(to))
        };
        let amounts: Vec<Decimal> = list.iter().map(|m| m.amount).collect();
        let (sum, shown) = deliver(&amounts, decimals);
        out.push(TableRow::Head(title, sum, amounts.iter().copied().sum()));
        for (m, shown) in list.into_iter().zip(shown) {
            let from_name = m
                .from
                .as_ref()
                .map_or("Ledger", |id| results.object_name(id));
            let to_name = results.object_name(&m.to);
            if fold(from_name).contains(&wanted) || fold(to_name).contains(&wanted) {
                out.push(TableRow::Move {
                    from: m.from.clone(),
                    from_name: from_name.into(),
                    to: m.to.clone(),
                    to_name: to_name.into(),
                    amount: m.amount,
                    shown,
                });
            }
        }
    }
    if !results.unallocated.is_empty() {
        let shown = results.stopped_shown;
        out.push(TableRow::Head("Unallocated".into(), shown, results.stopped));
    }
    for (at, shown) in results.stops_shown.iter().copied().enumerate() {
        if fold(&results.unallocated[at].object_name).contains(&wanted) {
            out.push(TableRow::Stopped { at, shown });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bands_fill_their_bars_and_related_follows_them() {
        let node = |who, column, left, right| Node {
            who,
            column,
            rank: 0,
            name: String::new(),
            pass_through: false,
            amount: Decimal::ONE,
            left,
            right,
        };
        let band = |from, to, size| Band {
            from,
            to,
            amount: Decimal::ONE,
            size,
        };
        let graph = Graph {
            nodes: vec![
                node(Who::Ledger, 0, 0.0, 10.0),
                node(Who::Object("a".into()), 1, 6.0, 6.0),
                node(Who::Object("b".into()), 1, 3.0, 0.0),
                node(Who::Stopped(0), 0, 1.0, 0.0),
                node(Who::Object("c".into()), 2, 6.0, 0.0),
            ],
            bands: vec![
                band(0, 1, 6.0),
                band(0, 2, 3.0),
                band(0, 3, 1.0),
                band(1, 4, 6.0),
            ],
            ranks: vec![1, 1, 1],
            titles: vec![Default::default(); 3],
        };
        let placed = place(&graph, vec2(900.0, 500.0));
        assert!(placed.height <= 500.0);
        let out: f32 = placed.bands[..3].iter().map(|b| b.2).sum();
        assert!((out - placed.bars[0].height()).abs() < 0.1);
        // What stops leaves below everything that goes on.
        assert!(placed.bands[2].0 > placed.bands[0].0 && placed.bands[2].0 > placed.bands[1].0);
        let (nodes, bands) = related(&graph, Some(1), None);
        assert_eq!(nodes, [true, true, false, false, true]);
        assert_eq!(bands, [true, false, false, true]);
    }
}
