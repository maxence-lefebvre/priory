use super::pass::in_order;
use super::*;

/// How long the desk shows the picker's last pass: past it, the daemon is not picking.
const STATUS_FOR: &str = "-5 minutes";

/// The desk's `keep_busy` field: the picker's last pass, its lines and who green trusts, or null
/// when the factory has no pools, the daemon has not picked within 5 minutes, or nothing waits, no
/// pool is off and green does not trust any setter.
pub fn desk(db: &Connection) -> rusqlite::Result<Value> {
    let data: Option<String> = db
        .query_row(
            &format!(
                "SELECT data FROM pool_status
                 WHERE at > strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '{STATUS_FOR}')"
            ),
            [],
            |row| row.get(0),
        )
        .optional()?;
    let Some(mut data) = data.and_then(|data| serde_json::from_str::<Value>(&data).ok()) else {
        return Ok(Value::Null);
    };
    let mut lines = Vec::new();
    let items = data["items"].as_i64().unwrap_or_default();
    if let Some(idle) = data["idle"].as_str() {
        let pools = data["pools"].as_i64().unwrap_or_default();
        let (items_wait, in_pools) = (
            if items == 1 {
                "item waits"
            } else {
                "items wait"
            },
            if pools == 1 { "pool" } else { "pools" },
        );
        lines.push(format!(
            "keep busy: {items} {items_wait} in {pools} {in_pools}; idle: {idle}"
        ));
    }
    crate::suppress::pools(&mut data);
    for pool in data["skipped_pools"].as_array().into_iter().flatten() {
        let line = format!(
            "keep busy: pool {} is {}",
            pool["name"].as_str().unwrap_or_default(),
            pool["reason"].as_str().unwrap_or_default()
        );
        let folded: i64 = pool["folded"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| entry["items"].as_i64())
            .sum();
        lines.push(match folded {
            0 => line,
            1 => format!("{line}; 1 item waits in it"),
            n => format!("{line}; {n} items wait in it"),
        });
    }
    if lines.is_empty() && data["green"] != Trust::Any.as_str() {
        return Ok(Value::Null);
    }
    data["lines"] = json!(lines);
    Ok(data)
}

/// `priory pools`: each pool's items in pick order, each one's skip reason, and the next pick.
pub fn listing(db: &Connection, factory: &Factory) -> rusqlite::Result<Value> {
    let Some(keep_busy) = &factory.keep_busy else {
        return Ok(json!({ "pools": [], "next": null }));
    };
    let mut first = std::collections::BTreeMap::new();
    let mut pools = Vec::new();
    let (off, down) = (off(db)?, down(db, factory)?);
    for pool in &keep_busy.value.pools {
        let mut rows = Vec::new();
        let out = out(&pool.name, &off, &down);
        for item in items(db, &pool.name)? {
            let skip = match &out {
                Some(reason) => Some(format!("pool {} is {reason}", pool.name)),
                None => skipped(db, &keep_busy.value.zones, pool, &item)?.map(Skip::reason),
            };
            if skip.is_none() {
                first.entry(pool.name.as_str()).or_insert(item.key.clone());
            }
            rows.push(json!({
                "key": item.key,
                "title": item.title,
                "zone": item.zone,
                "picked_as": item.read_zone,
                "skipped": skip,
            }));
        }
        pools.push(json!({
            "name": pool.name,
            "band": pool.band(),
            "runner": pool.runner,
            "weight": pool.weight,
            "off": off.contains(&pool.name),
            "down": down.iter().find(|(name, _)| *name == pool.name).map(|(_, reason)| reason),
            "items": rows,
        }));
    }
    // The next pick follows the picker's walk on this machine's runner.
    let runner = crate::runners::runner(factory, priory_runtime::room::hostname().as_deref())
        .unwrap_or(None);
    let mut out = off.clone();
    out.extend(down.into_iter().map(|(name, _)| name));
    let next = in_order(db, factory, runner.as_deref(), &out, &keep_busy.value.pools)?
        .into_iter()
        .find_map(|pool| {
            let key = first.get(pool.name.as_str())?;
            Some(json!({ "pool": pool.name, "key": key }))
        });
    Ok(json!({
        "depth": keep_busy.value.depth.get(),
        "green": keep_busy.value.zones.green_trust().map(Trust::as_str),
        "unstarted": unstarted(db)?,
        "pools": pools,
        "next": next,
    }))
}
