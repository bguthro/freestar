// SPDX-License-Identifier: GPL-3.0-or-later
//! The models table: which scope model this is and the fixed answers of that model, as data.
//! The table lives in `/usr/lib/freestar/models.json`; the program has no model constants and no
//! `if model == ...` logic (design §6). It lists only values the host cannot report itself.

use serde_json::Value;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ModelFields {
    pub product_model: Option<String>,
    pub can_star_mode_sel_cam: Option<bool>,
    pub custom_model: Option<String>,
}

#[derive(Debug)]
struct Row {
    needle: String,
    exact: bool,
    fields: ModelFields,
}

#[derive(Debug, Default)]
pub struct Models {
    rows: Vec<Row>,
}

impl Models {
    /// A JSON array of `{"match": "...", "exact": bool (optional), "fields": {...}}`.
    /// `match` is a substring of the board string, or the whole string when `exact` is true.
    pub fn parse(json: &str) -> Result<Models, String> {
        let v: Value = serde_json::from_str(json).map_err(|e| format!("not JSON: {e}"))?;
        let arr = v.as_array().ok_or("top level must be an array")?;
        let mut rows = Vec::new();
        for (i, row) in arr.iter().enumerate() {
            let o = row.as_object().ok_or(format!("row {i}: not an object"))?;
            let needle = o
                .get("match")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .ok_or(format!("row {i}: `match` must be a non-empty string"))?
                .to_string();
            let exact = match o.get("exact") {
                None => false,
                Some(Value::Bool(b)) => *b,
                Some(_) => return Err(format!("row {i}: `exact` must be a boolean")),
            };
            let f = o
                .get("fields")
                .and_then(Value::as_object)
                .ok_or(format!("row {i}: `fields` must be an object"))?;
            let fields = ModelFields {
                product_model: opt_str(f.get("product_model"), i, "product_model")?,
                can_star_mode_sel_cam: match f.get("can_star_mode_sel_cam") {
                    None => None,
                    Some(Value::Bool(b)) => Some(*b),
                    Some(_) => return Err(format!("row {i}: can_star_mode_sel_cam must be a boolean")),
                },
                custom_model: opt_str(f.get("custom_model"), i, "custom_model")?,
            };
            rows.push(Row { needle, exact, fields });
        }
        Ok(Models { rows })
    }

    /// The first row, in file order, that matches the board string (NULs and surrounding
    /// whitespace removed first).
    pub fn lookup(&self, board: &str) -> Option<&ModelFields> {
        let board = board.trim_matches(|c: char| c == '\0' || c.is_whitespace());
        self.rows
            .iter()
            .find(|r| if r.exact { board == r.needle } else { board.contains(&r.needle) })
            .map(|r| &r.fields)
    }
}

fn opt_str(v: Option<&Value>, row: usize, name: &str) -> Result<Option<String>, String> {
    match v {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("row {row}: {name} must be a string")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = r#"[
      {"match":"S50P Board","fields":{"product_model":"Seestar S50P","can_star_mode_sel_cam":true}},
      {"match":"S30P Board","fields":{"product_model":"Seestar S30P","can_star_mode_sel_cam":true}},
      {"match":"S30 Board","fields":{"product_model":"Seestar S30","can_star_mode_sel_cam":false}},
      {"match":"ZWO SeeStar Board V0.1 (Rockchip-RV1126-Linux)","exact":true,
       "fields":{"product_model":"Seestar S50","can_star_mode_sel_cam":false}}
    ]"#;

    fn pm(m: &Models, board: &str) -> Option<String> {
        m.lookup(board).and_then(|f| f.product_model.clone())
    }

    #[test]
    fn lookup_order_and_tokens() {
        let m = Models::parse(TABLE).unwrap();
        assert_eq!(pm(&m, "ZWO SeeStar S50P Board V0.1").as_deref(), Some("Seestar S50P"));
        assert_eq!(pm(&m, "ZWO SeeStar S30P Board").as_deref(), Some("Seestar S30P"));
        // S30 must not match inside an S30P string, nor S30P inside S30.
        assert_eq!(pm(&m, "ZWO SeeStar S30 Board").as_deref(), Some("Seestar S30"));
        assert_eq!(pm(&m, "ZWO SeeStar Board V0.1 (Rockchip-RV1126-Linux)").as_deref(), Some("Seestar S50"));
    }

    #[test]
    fn unknown_boards_match_nothing() {
        let m = Models::parse(TABLE).unwrap();
        // An S50 v2 is deliberately unsupported; it must not fall through to the S50 row.
        assert_eq!(pm(&m, "ZWO SeeStar S50v2 Board V0.1 (Rockchip-RV1126-Linux)"), None);
        assert_eq!(pm(&m, "ZWO SeeStar Board V0.1 (Rockchip-RV1126-Linux) extra"), None);
        assert_eq!(pm(&m, ""), None);
    }

    #[test]
    fn nul_and_whitespace_are_stripped() {
        let m = Models::parse(TABLE).unwrap();
        assert_eq!(
            pm(&m, "ZWO SeeStar Board V0.1 (Rockchip-RV1126-Linux)\0\n").as_deref(),
            Some("Seestar S50")
        );
    }

    #[test]
    fn flags_come_through() {
        let m = Models::parse(TABLE).unwrap();
        assert_eq!(m.lookup("x S30P Board").unwrap().can_star_mode_sel_cam, Some(true));
        assert_eq!(m.lookup("x S30 Board").unwrap().can_star_mode_sel_cam, Some(false));
    }

    #[test]
    fn bad_tables_are_errors() {
        for bad in [
            "not json",
            "{}",
            r#"[{"fields":{}}]"#,
            r#"[{"match":"","fields":{}}]"#,
            r#"[{"match":"x"}]"#,
            r#"[{"match":"x","fields":{"product_model":5}}]"#,
            r#"[{"match":"x","exact":"yes","fields":{}}]"#,
        ] {
            assert!(Models::parse(bad).is_err(), "{bad}");
        }
    }
}
