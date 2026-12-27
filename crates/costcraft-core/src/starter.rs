//! What a new model starts from. Names and grouping are original to CostCraft.

use std::collections::BTreeMap;

use crate::*;

/// An empty model with four proposed tiers and the dimensions most ledgers can fill.
pub fn starter_model(name: &str, currency: &str) -> Model {
    let tier = |id: &str, name: &str| Tier {
        id: id.into(),
        name: name.into(),
    };
    let dimension = |id: &str, name: &str| Dimension {
        id: id.into(),
        name: name.into(),
    };
    let metric = |id: &str, name: &str, unit: &str, pair| Metric {
        id: id.into(),
        name: name.into(),
        unit: unit.into(),
        pair,
    };
    Model {
        settings: Settings {
            name: name.into(),
            currency: currency.into(),
            decimals: 2,
            fiscal_year_start: 1,
        },
        tiers: vec![
            tier("cost-items", "Cost items"),
            tier("towers", "Towers"),
            tier("applications", "Applications"),
            tier("business-units", "Business units"),
        ],
        dimensions: vec![
            dimension("account", "Account"),
            dimension("cost-centre", "Cost centre"),
            dimension("vendor", "Vendor"),
            dimension("description", "Description"),
            dimension("application", "Application"),
            dimension("site", "Site"),
        ],
        metrics: vec![
            metric("users", "Users", "users", false),
            metric("headcount", "Headcount", "people", false),
            metric("servers", "Servers", "servers", false),
            metric("hours", "Hours", "hours", true),
        ],
        objects: BTreeMap::new(),
        assignment_rules: vec![],
        allocation_rules: vec![],
        taxonomies: vec![starter_taxonomy()],
        import_profiles: vec![],
    }
}

/// A small original classification of technology cost, written for CostCraft.
pub fn starter_taxonomy() -> Taxonomy {
    type Group = (
        &'static str,
        &'static str,
        &'static [(&'static str, &'static str)],
    );
    let groups: [Group; 6] = [
        (
            "people",
            "People",
            &[
                ("people.staff", "Own staff"),
                ("people.contract", "Contracted staff"),
                ("people.growth", "Training and travel"),
            ],
        ),
        (
            "bought",
            "Bought technology",
            &[
                ("bought.machines", "Machines and devices"),
                ("bought.licences", "Licences and subscriptions"),
                ("bought.upkeep", "Upkeep contracts"),
            ],
        ),
        (
            "rented",
            "Rented capacity",
            &[
                ("rented.cloud", "Cloud consumption"),
                ("rented.hosting", "Hosting and colocation"),
                ("rented.lines", "Lines and connectivity"),
            ],
        ),
        (
            "services",
            "Services from others",
            &[
                ("services.run", "Run by a partner"),
                ("services.advice", "Advice and projects"),
            ],
        ),
        (
            "places",
            "Places",
            &[
                ("places.rooms", "Server rooms and power"),
                ("places.offices", "Offices"),
            ],
        ),
        (
            "other",
            "Everything else",
            &[
                ("other.writeoff", "Write-downs and depreciation"),
                ("other.internal", "Charges from inside the company"),
            ],
        ),
    ];
    let mut categories = Vec::new();
    for (id, name, below) in groups {
        categories.push(Category {
            id: id.into(),
            name: name.into(),
            parent: None,
        });
        categories.extend(below.iter().map(|(child, name)| Category {
            id: (*child).into(),
            name: (*name).into(),
            parent: Some(id.into()),
        }));
    }
    Taxonomy {
        id: "costcraft-starter".into(),
        name: "CostCraft starter".into(),
        version: "1".into(),
        categories,
    }
}
