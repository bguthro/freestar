// SPDX-License-Identifier: GPL-3.0-or-later
//! The app's view plan under the hand-over (design `2026-12-16-view-plan-design.md`): targets with clock windows, run one after the other.
use serde_json::{json, Value};

const DAY: u64 = 86_400;

/// One target of a plan.
pub(crate) struct Item {
    pub(crate) name: String,
    pub(crate) ra_dec: (f64, f64),
    pub(crate) start_min: i64,
    pub(crate) duration_min: i64,
    pub(crate) exposure_ms: u64,
    pub(crate) lp: bool,
    pub(crate) skip: bool,
    pub(crate) tele: bool,
    /// What the goto is asked with, in the shape of a view start.
    pub(crate) params: Value,
}

pub(crate) struct Plan {
    pub(crate) items: Vec<Item>,
    pub(crate) go_home: bool,
}

/// A plan the front can run, or 207.
pub(crate) fn parse(params: &Value) -> Result<Plan, i64> {
    let list = params["list"].as_array().filter(|l| !l.is_empty()).ok_or(207)?;
    let items = list
        .iter()
        .map(|i| {
            let ra_dec = i["target_ra_dec"].as_array().and_then(|t| Some((t.first()?.as_f64()?, t.get(1)?.as_f64()?))).ok_or(207)?;
            let exposure_ms = i["camera"]["exp_ms"]["stack_l"].as_u64().filter(|e| (1..=600_000).contains(e)).ok_or(207)?;
            let duration_min = i["duration_min"].as_i64().filter(|d| *d >= 1).ok_or(207)?;
            let name = i["target_name"].as_str().unwrap_or("Unknown").to_owned();
            let lp = i["lp_filter"] == true;
            Ok(Item {
                params: json!({"target_ra_dec": [ra_dec.0, ra_dec.1], "target_name": name, "lp_filter": lp, "mode": "star"}),
                name,
                ra_dec,
                start_min: i["start_min"].as_i64().ok_or(207)?,
                duration_min,
                exposure_ms,
                lp,
                skip: i["skip"] == true,
                tele: i["camera_mode"].as_str().is_none_or(|m| m == "tele"),
            })
        })
        .collect::<Result<_, i64>>()?;
    Ok(Plan { items, go_home: params["viewplan_gohome"] == true })
}

/// Where an item's clock window is, in seconds.
#[derive(Debug, PartialEq)]
pub(crate) enum Window {
    Passed,
    /// Seconds until it opens.
    Waiting(u64),
    /// Seconds left in it.
    Open(u64),
}

/// `now` is seconds into the local day. A start of 1440 minutes or more is the next day, and a window may run past midnight.
pub(crate) fn window(item: &Item, now: u64) -> Window {
    let start = (item.start_min.max(0) as u64 * 60) % DAY;
    let end = start + item.duration_min as u64 * 60;
    if now >= start && now < end {
        Window::Open(end - now)
    } else if end > DAY && now + DAY < end {
        Window::Open(end - now - DAY)
    } else if now < start {
        Window::Waiting(start - now)
    } else {
        Window::Passed
    }
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
