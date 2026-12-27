//! Reports as text: aligned tables with figures rounded so that they add up (ADR 0005).

use std::collections::BTreeMap;
use std::io::Write;

use costcraft_core::*;
use serde::Serialize;

use crate::ops::*;

/// Exact figures as JSON, or the text a person reads.
pub fn show<T: Serialize>(json: bool, report: &T, text: impl FnOnce(&T) -> String) -> Res<()> {
    let out = if json {
        serde_json::to_string_pretty(report)?
    } else {
        safe(&text(report))
    };
    // A reader that has seen enough, such as `head`, is not a failure.
    match writeln!(std::io::stdout(), "{}", out.trim_end()) {
        Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => Err(e.into()),
        _ => Ok(()),
    }
}

/// Text from files and agents must not move the cursor, recolour, reorder or hide what is on screen:
/// a proposal could otherwise hide what it changes.
pub fn safe(text: &str) -> String {
    let unsafe_char = |c: char| {
        (c.is_control() && c != '\n')
            || matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
    };
    text.replace(unsafe_char, "\u{fffd}")
}

pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

const L: bool = false;
const R: bool = true;

fn table(head: &[(&str, bool)], rows: &[Vec<String>]) -> String {
    let title: Vec<String> = head.iter().map(|(name, _)| (*name).to_string()).collect();
    let width = |i: usize| {
        std::iter::once(&title)
            .chain(rows)
            .map(|r| r[i].chars().count())
            .max()
            .unwrap_or(0)
    };
    let widths: Vec<usize> = (0..head.len()).map(width).collect();
    let line = |cells: &Vec<String>| {
        let cells: Vec<String> = cells
            .iter()
            .enumerate()
            .map(|(i, cell)| {
                let (width, cell) = (widths[i], cell.replace(['\n', '\r', '\t'], " "));
                if head[i].1 == R {
                    format!("{cell:>width$}")
                } else {
                    format!("{cell:<width$}")
                }
            })
            .collect();
        format!("{}\n", cells.join("  ").trim_end())
    };
    let rule: Vec<String> = widths.iter().map(|w| "-".repeat(*w)).collect();
    [&title, &rule]
        .into_iter()
        .chain(rows)
        .map(line)
        .collect::<String>()
}

fn list(title: &str, items: &[String]) -> String {
    if items.is_empty() {
        return String::new();
    }
    let items: String = items
        .iter()
        .map(|i| format!("  - {}\n", one_line(i)))
        .collect();
    format!("\n{title}:\n{items}")
}

fn heading(b: &Basis) -> String {
    let periods = match b.periods.as_slice() {
        [first, .., last] => format!("{first} to {last}"),
        [one] => one.to_string(),
        [] => String::new(),
    };
    let scenario = b
        .scenario
        .as_ref()
        .map(|s| format!(", scenario {s}"))
        .unwrap_or_default();
    let empty = if b.ledger_lines == 0 {
        "\nNo ledger lines here."
    } else {
        ""
    };
    format!(
        "{} {periods}{scenario}: ledger total {} {} from {} lines{empty}\n\n",
        b.version,
        b.ledger_total.to_fixed(b.decimals),
        b.currency,
        b.ledger_lines
    )
}

/// One delivered column: its total, then its cells.
fn column(values: impl Iterator<Item = Decimal>, decimals: u8) -> (String, Vec<String>) {
    let (total, parts) = deliver(&values.collect::<Vec<_>>(), decimals);
    let text = |d: Decimal| d.to_fixed(decimals);
    (text(total), parts.into_iter().map(text).collect())
}

fn reason_label(reason: &Reason) -> String {
    reason.label().into()
}

fn reasons(amounts: &BTreeMap<Reason, Decimal>, decimals: u8) -> String {
    let (total, cells) = column(amounts.values().copied(), decimals);
    let mut rows: Vec<Vec<String>> = amounts
        .keys()
        .zip(cells)
        .map(|(reason, amount)| vec![reason_label(reason), amount])
        .collect();
    rows.push(vec!["Total".into(), total]);
    table(&[("Unallocated cost", L), ("Amount", R)], &rows)
}

pub fn answer(a: &Answer) -> String {
    let mut out = format!("{}, amounts in {}\n", one_line(&a.about), a.currency);
    for line in a.filters.iter().chain(&a.notes) {
        out += &format!("{}\n", one_line(line));
    }
    let columns = a.columns();
    let levels = a.levels.join(" / ");
    let mut head = vec![(levels.as_str(), L)];
    head.extend(columns.iter().map(|c| (c.as_str(), R)));
    let row = |name: String, cells: &[Decimal]| {
        let figure = |f| match f {
            Figure::Amount(amount) => amount.to_fixed(a.decimals),
            Figure::Change(amount) if amount > Decimal::ZERO => {
                format!("+{}", amount.to_fixed(a.decimals))
            }
            Figure::Change(amount) => amount.to_fixed(a.decimals),
            Figure::Share(share) => share.map_or("-".into(), |s| format!("{:.1}%", s * 100.0)),
            Figure::Growth(share) => share.map_or("-".into(), |s| format!("{:+.1}%", s * 100.0)),
        };
        std::iter::once(name)
            .chain(a.figures(cells).into_iter().map(figure))
            .collect::<Vec<String>>()
    };
    let mut rows: Vec<Vec<String>> = a
        .pivot
        .rows
        .iter()
        .map(|r| {
            row(
                format!("{}{}", "  ".repeat(r.depth), r.member.name),
                &r.cells,
            )
        })
        .collect();
    rows.push(row("Total".into(), &a.pivot.totals));
    out + "\n" + &table(&head, &rows)
}

pub fn reports(saved: &[SavedReport]) -> String {
    if saved.is_empty() {
        return "No reports are saved. Add the usual ones with: report standard FILE\n".into();
    }
    let rows: Vec<Vec<String>> = saved
        .iter()
        .map(|s| {
            vec![
                s.report.id.clone(),
                s.report.name.clone(),
                match s.problems.as_slice() {
                    [] => "ready".into(),
                    problems => problems.join("; "),
                },
            ]
        })
        .collect();
    table(&[("Report", L), ("Name", L), ("State", L)], &rows)
}

pub fn info(i: &Info) -> String {
    let s = &i.settings;
    let mut out = format!(
        "{}\nReporting currency {}, {} decimals, fiscal year from month {}, revision {}\n\n",
        one_line(&s.name),
        s.currency,
        s.decimals,
        s.fiscal_year_start,
        i.revision
    );
    let tiers: Vec<Vec<String>> = i
        .tiers
        .iter()
        .map(|t| vec![t.id.clone(), t.name.clone(), t.objects.to_string()])
        .collect();
    out += &table(&[("Tier", L), ("Name", L), ("Cost objects", R)], &tiers);
    out += "\n";
    let counts: Vec<Vec<String>> = i
        .counts
        .iter()
        .map(|(what, n)| vec![what.replace('_', " "), n.to_string()])
        .collect();
    out += &table(&[("Content", L), ("Count", R)], &counts);
    out += "\n";
    let mut periods = Vec::new();
    for version in &i.versions {
        if version.periods.is_empty() {
            periods.push(vec![
                version.id.clone(),
                version.name.clone(),
                String::new(),
                "0".into(),
                String::new(),
            ]);
        }
        for p in &version.periods {
            periods.push(vec![
                version.id.clone(),
                version.name.clone(),
                p.period.to_string(),
                p.ledger_lines.to_string(),
                if p.closed { "closed" } else { "open" }.into(),
            ]);
        }
    }
    out += &table(
        &[
            ("Version", L),
            ("Name", L),
            ("Period", L),
            ("Ledger lines", R),
            ("State", L),
        ],
        &periods,
    );
    if !i.imports.is_empty() {
        let rows: Vec<Vec<String>> = i
            .imports
            .iter()
            .map(|b| {
                vec![
                    b.id.clone(),
                    b.source.clone(),
                    b.version.clone(),
                    b.period.to_string(),
                    b.ledger_lines.to_string(),
                    b.left_out.to_string(),
                    b.file.clone(),
                ]
            })
            .collect();
        out += "\n";
        out += &table(
            &[
                ("Import", L),
                ("Source", L),
                ("Version", L),
                ("Period", L),
                ("Ledger lines", R),
                ("Left out", R),
                ("File", L),
            ],
            &rows,
        );
    }
    out += &list("Sources with a stored profile", &i.sources);
    if !i.scenarios.is_empty() {
        let rows: Vec<Vec<String>> = i
            .scenarios
            .iter()
            .map(|s| {
                vec![
                    s.id.clone(),
                    s.name.clone(),
                    s.version.clone(),
                    s.changes.to_string(),
                ]
            })
            .collect();
        out += "\n";
        out += &table(
            &[
                ("Scenario", L),
                ("Name", L),
                ("Over version", L),
                ("Changes", R),
            ],
            &rows,
        );
    }
    out
}

fn warnings(rows: &[WarningRow]) -> String {
    let mut out = String::new();
    for w in rows {
        let on = w
            .object
            .as_ref()
            .map(|o| format!(" on {o}"))
            .unwrap_or_default();
        let missing = match w.missing.as_slice() {
            [] => String::new(),
            ids if ids.len() > 10 => {
                format!(": {} and {} more", ids[..10].join(", "), ids.len() - 10)
            }
            ids => format!(": {}", ids.join(", ")),
        };
        let line = format!(
            "{} rule \"{}\"{on}: {}{missing} {}",
            w.period,
            w.rule_name,
            w.reason.label(),
            w.detail
        );
        out += &format!("  - {}\n", one_line(&line));
    }
    out
}

pub fn run(r: &RunReport) -> String {
    let decimals = r.basis.decimals;
    // Only a range over a period closed with other tiers has this column.
    let other_models = r.tiers.iter().any(|t| !t.without_tier.is_zero());
    let rows: Vec<Vec<String>> = r
        .tiers
        .iter()
        .map(|t| {
            let exact = [t.charges, t.credits, t.unallocated_before, t.without_tier];
            let (total, parts) = deliver(&exact, decimals);
            let mut figures = vec![parts[0], parts[1], parts[0] + parts[1], parts[2]];
            figures.extend(other_models.then_some(parts[3]));
            figures.extend([total, t.pass_through]);
            let mut row = vec![t.name.clone()];
            row.extend(figures.iter().map(|d| d.to_fixed(decimals)));
            row
        })
        .collect();
    let mut head = vec![
        ("Tier", L),
        ("Charges", R),
        ("Credits", R),
        ("Arrived", R),
        ("Unallocated before", R),
    ];
    head.extend(other_models.then_some(("Periods without it", R)));
    head.extend([("Total", R), ("Of which pass-through", R)]);
    let mut out = heading(&r.basis);
    out += &table(&head, &rows);
    out += "\n";
    out += &reasons(&r.unallocated, decimals);
    out += &format!("\nWarnings: {}\n", r.warnings.len());
    out += &warnings(&r.warnings);
    if r.reconciles {
        out += "Every tier reconciles to the ledger total.\n";
    } else {
        out += "THIS DOES NOT RECONCILE.\n";
        out += &list("Problems", &r.problems);
    }
    out
}

pub fn tier(r: &TierReport) -> String {
    let decimals = r.basis.decimals;
    // The cost that stopped earlier ends the table, so that it adds up to the ledger total.
    let rest = [r.unallocated_before, r.without_tier];
    let tree = |value: &dyn Fn(&TierObject) -> Decimal, rest: [Decimal; 2]| {
        let mut rows: Vec<(usize, Decimal)> =
            r.objects.iter().map(|o| (o.row.depth, value(o))).collect();
        rows.extend(rest.map(|d| (0, d)));
        deliver_tree(&rows, decimals)
    };
    let columns = [
        tree(&|o| o.net, rest),
        tree(&|o| o.row.cost.arrived, rest),
        tree(&|o| o.row.cost.from_peers, Default::default()),
        tree(&|o| o.row.cost.to_peers, Default::default()),
        tree(&|o| o.row.cost.unallocated, Default::default()),
    ];
    let mut head = vec![
        ("Id", L),
        ("Cost object", L),
        ("Cost", R),
        ("Arrived", R),
        ("From peers", R),
        ("To peers", R),
        ("Unallocated here", R),
    ];
    if let Some(a) = &r.average {
        head.extend([(a.metric_name.as_str(), R), ("Unit cost", R)]);
    }
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut push = |name: [String; 2], at: Option<usize>, unit: Option<[String; 2]>| {
        let mut row = name.to_vec();
        row.extend(
            columns
                .iter()
                .map(|(total, parts)| at.map_or(*total, |i| parts[i]).to_fixed(decimals)),
        );
        if r.average.is_some() {
            row.extend(unit.unwrap_or_default());
        }
        rows.push(row);
    };
    for (i, o) in r.objects.iter().enumerate() {
        let kind = if o.row.pass_through {
            " (pass-through)"
        } else {
            ""
        };
        let name = format!("{}{}{kind}", "  ".repeat(o.row.depth), o.row.name);
        let unit = o
            .unit
            .as_ref()
            .filter(|_| !o.row.pass_through)
            .map(|u| unit_cells(u, decimals));
        push([o.row.id.clone(), name], Some(i), unit);
    }
    push(
        [String::new(), "Unallocated before this tier".into()],
        Some(r.objects.len()),
        None,
    );
    if !r.without_tier.is_zero() {
        push(
            [String::new(), "Periods without this tier".into()],
            Some(r.objects.len() + 1),
            None,
        );
    }
    push([String::new(), "Total".into()], None, None);
    let mut out = heading(&r.basis);
    out += &format!("{}\n", one_line(&r.name));
    out += &table(&head, &rows);
    if let Some(a) = &r.average {
        let [quantity, cost] = unit_cells(&a.unit, decimals);
        out += &format!(
            "\nAverage cost for one unit of \"{}\": {cost}, over {quantity}. Pass-through objects are left out.\n",
            one_line(&a.metric_name)
        );
        if r.basis.periods.len() > 1 {
            out += "Values are added up over the periods: this is the cost for one unit in one period.\n";
        }
        if a.objects_left_out > 0 {
            out += &format!(
                "Cost objects without a value, which are not in the average: {}\n",
                a.objects_left_out
            );
        }
    }
    out
}

/// Unit costs do not add up to anything, and small ones need more places than an amount.
fn unit_cells(unit: &Unit, decimals: u8) -> [String; 2] {
    let known = |d: Option<String>| d.unwrap_or_else(|| "unknown".into());
    [
        known(unit.quantity.map(|q| q.to_string())),
        known(unit.unit_cost.map(|c| c.to_fixed(decimals + 2))),
    ]
}

pub fn unallocated(r: &UnallocatedReport) -> String {
    let (total, amounts) = column(r.rows.iter().map(|x| x.amount), r.basis.decimals);
    let mut rows: Vec<Vec<String>> = r
        .rows
        .iter()
        .zip(amounts)
        .map(|(x, amount)| {
            vec![
                x.tier.clone().unwrap_or_default(),
                x.object_name.clone(),
                reason_label(&x.reason),
                x.rule_name.clone(),
                x.detail.clone(),
                amount,
            ]
        })
        .collect();
    rows.push(vec![
        "Total".into(),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        total,
    ]);
    heading(&r.basis)
        + &table(
            &[
                ("Tier", L),
                ("Stopped at", L),
                ("Reason", L),
                ("Rule", L),
                ("Detail", L),
                ("Amount", R),
            ],
            &rows,
        )
}

pub fn rules(r: &RuleReport) -> String {
    let (_, moved) = column(r.rules.iter().map(|x| x.moved), r.basis.decimals);
    let (_, stopped) = column(r.rules.iter().map(|x| x.unallocated), r.basis.decimals);
    let rows: Vec<Vec<String>> = r
        .rules
        .iter()
        .zip(moved.into_iter().zip(stopped))
        .map(|(x, (moved, stopped))| {
            vec![
                x.id.clone(),
                x.name.clone(),
                x.tier.clone(),
                moved,
                stopped,
                x.warnings.to_string(),
            ]
        })
        .collect();
    heading(&r.basis)
        + &table(
            &[
                ("Allocation rule", L),
                ("Name", L),
                ("From tier", L),
                ("Moved", R),
                ("Unallocated", R),
                ("Warnings", R),
            ],
            &rows,
        )
}

pub fn moves(r: &MoveReport) -> String {
    let (_, amounts) = column(r.moves.iter().map(|m| m.amount), r.basis.decimals);
    let rows: Vec<Vec<String>> = r
        .moves
        .iter()
        .zip(amounts)
        .map(|(m, amount)| {
            let from = m.from.clone().unwrap_or_else(|| "(ledger)".into());
            vec![from, m.to.clone(), amount]
        })
        .collect();
    heading(&r.basis) + &table(&[("From", L), ("To", L), ("Amount", R)], &rows)
}

fn differences(r: &CompareReport) -> String {
    let decimals = r.b.decimals;
    let mut rows = Vec::new();
    // Each tier adds up to the ledger total on both sides.
    for tier in r.rows.chunk_by(|x, y| x.row.tier == y.row.tier) {
        let (total_a, a) = deliver(&tier.iter().map(|x| x.row.a).collect::<Vec<_>>(), decimals);
        let (total_b, b) = deliver(&tier.iter().map(|x| x.row.b).collect::<Vec<_>>(), decimals);
        let mut push = |id: String, name: String, a: Decimal, b: Decimal| {
            let mut row = vec![tier[0].row.tier.clone(), id, name];
            row.extend([a, b, b - a].map(|d| d.to_fixed(decimals)));
            rows.push(row);
        };
        for (i, x) in tier.iter().enumerate() {
            let id = x.row.object.clone().unwrap_or_default();
            push(id, x.row.name.clone(), a[i], b[i]);
        }
        push(String::new(), "Total".into(), total_a, total_b);
    }
    table(
        &[
            ("Tier", L),
            ("Id", L),
            ("Cost object", L),
            ("A", R),
            ("B", R),
            ("B - A", R),
        ],
        &rows,
    )
}

pub fn compare(r: &CompareReport) -> String {
    format!(
        "A: {}\nB: {}\n\n{}",
        heading(&r.a).trim_end(),
        heading(&r.b).trim_end(),
        differences(r)
    )
}

pub fn effect(e: &Effect) -> String {
    let mut out = format!(
        "Before: {}\nAfter:  {}\n",
        heading(&e.figures.a).trim_end(),
        heading(&e.figures.b).trim_end()
    );
    out += &list("Also", &e.notices);
    out += &list("DOES NOT RECONCILE", &e.problems);
    if e.figures.rows.is_empty() {
        return out + "\nNo figure changes.\n";
    }
    out += "\nFigures that change (A before, B after):\n";
    out += &differences(&e.figures);
    let kinds: BTreeMap<Reason, [Decimal; 2]> = e
        .unallocated_before
        .keys()
        .chain(e.unallocated_after.keys())
        .map(|r| {
            let of = |m: &BTreeMap<Reason, Decimal>| m.get(r).copied().unwrap_or_default();
            (*r, [of(&e.unallocated_before), of(&e.unallocated_after)])
        })
        .collect();
    let decimals = e.figures.b.decimals;
    let (total_a, a) = column(kinds.values().map(|v| v[0]), decimals);
    let (total_b, b) = column(kinds.values().map(|v| v[1]), decimals);
    let mut rows: Vec<Vec<String>> = kinds
        .keys()
        .zip(a.into_iter().zip(b))
        .map(|(r, (a, b))| vec![reason_label(r), a, b])
        .collect();
    rows.push(vec!["Total".into(), total_a, total_b]);
    out += "\n";
    out + &table(
        &[("Unallocated cost", L), ("Before", R), ("After", R)],
        &rows,
    )
}

pub fn trace(r: &TraceReport) -> String {
    let decimals = r.basis.decimals;
    let from = r
        .from
        .as_ref()
        .map(|f| format!(" from {f}"))
        .unwrap_or_default();
    let mut out = heading(&r.basis);
    out += &format!(
        "{} {} ({}){from}: {}\n",
        if r.arrived || r.from.is_some() {
            "Cost that arrived at"
        } else {
            "Cost of"
        },
        r.object,
        one_line(&r.object_name),
        r.amount.to_fixed(decimals)
    );
    if !r.steps.is_empty() {
        let rows: Vec<Vec<String>> = r
            .steps
            .iter()
            .map(|s| {
                vec![
                    s.period.to_string(),
                    s.from.clone(),
                    s.to.clone(),
                    s.rule_name.clone(),
                    s.weight.to_string(),
                    s.weight_total.to_string(),
                    s.amount.to_fixed(decimals),
                ]
            })
            .collect();
        out += &format!(
            "\nSteps, nearest first ({} of {}):\n",
            rows.len(),
            r.steps_total
        );
        out += &table(
            &[
                ("Period", L),
                ("From", L),
                ("To", L),
                ("Rule", L),
                ("Weight", R),
                ("Of", R),
                ("Amount", R),
            ],
            &rows,
        );
    }
    if !r.warnings.is_empty() {
        out += "\nWarnings of these rules:\n";
        out += &warnings(&r.warnings);
    }
    let shown: Decimal = r.lines.iter().map(|l| l.share).sum();
    let shares = r.lines.iter().map(|l| l.share);
    let (total, cells) = column(shares.chain([r.amount - shown]), decimals);
    let mut rows: Vec<Vec<String>> = r
        .lines
        .iter()
        .zip(&cells)
        .map(|(l, share)| {
            let dimensions: Vec<String> = l
                .dimensions
                .iter()
                .map(|(id, value)| format!("{id}={value}"))
                .collect();
            vec![
                l.period.to_string(),
                l.file.clone(),
                l.row.to_string(),
                l.amount.to_fixed(decimals),
                share.clone(),
                dimensions.join(", "),
            ]
        })
        .collect();
    let mut last = |name: String, share: String| {
        rows.push(vec![
            String::new(),
            name,
            String::new(),
            String::new(),
            share,
            String::new(),
        ]);
    };
    let more = r.lines_total - r.lines.len();
    if more > 0 {
        last(format!("{more} more lines"), cells[cells.len() - 1].clone());
    }
    last("Total".into(), total);
    out += &format!(
        "\nLedger lines, largest share first ({} of {}):\n",
        r.lines.len(),
        r.lines_total
    );
    out + &table(
        &[
            ("Period", L),
            ("File", L),
            ("Row", R),
            ("Line amount", R),
            ("Share", R),
            ("Dimensions", L),
        ],
        &rows,
    )
}

/// The commands whole: a description alone does not say what a rule does.
pub fn commands(commands: &[Command]) -> Res<String> {
    let mut out = String::from("\nChanges:\n");
    for (i, command) in commands.iter().enumerate() {
        let json = serde_json::to_string(command)?;
        out += &format!("  {}. {}\n", i + 1, one_line(&command.describe()));
        match json.char_indices().nth(2000) {
            Some((at, _)) => out += &format!("     {} … (--json shows it whole)\n", &json[..at]),
            None => out += &format!("     {json}\n"),
        }
    }
    Ok(out)
}

pub fn proposal(p: &costcraft_io::Proposal, doubt: Option<&str>) -> Res<String> {
    let mut out = format!(
        "Proposal: {}\nAuthor: {}\nReason: {}\n",
        one_line(&p.title),
        one_line(&p.author),
        one_line(&p.reason),
    );
    if let Some(doubt) = doubt {
        out += &format!("WARNING: {}.\n", one_line(doubt));
    }
    out += &list("Evidence", &p.evidence);
    out += &list("Unsure about", &p.unsure);
    out += &commands(&p.commands)?;
    out += "\n";
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_cannot_steer_the_terminal() {
        assert_eq!(
            safe("a\u{1b}[2Kb\u{202e}\u{200b}\n"),
            "a\u{fffd}[2Kb\u{fffd}\u{fffd}\n"
        );
    }
}
