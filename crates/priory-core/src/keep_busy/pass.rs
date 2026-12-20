use super::*;

/// One pass of the picker, or None without `keep-busy.toml`.
pub(super) fn walk(
    db: &mut Connection,
    factory: &Factory,
    runner: Option<&str>,
    room: &dyn Fn(Option<&Agent>) -> Option<String>,
) -> Result<Option<Pass>, Box<dyn std::error::Error>> {
    let Some(keep_busy) = &factory.keep_busy else {
        return Ok(None);
    };
    type Walked = Result<Option<Pass>, Box<dyn std::error::Error>>;
    // The start checks' reasons open with "waits: ", which the line's "idle: " already says.
    let idle = |reason: String| -> Walked {
        let reason = reason
            .strip_prefix("waits: ")
            .map_or(reason.clone(), str::to_owned);
        Ok(Some(Pass::Idle(reason)))
    };
    let depth = keep_busy.value.depth.get();
    if unstarted(db)? >= depth {
        return idle(format!(
            "the picked tasks that have not started reach the depth of {depth}"
        ));
    }
    let checks = Checks::new(db, factory, runner)?;
    if let Some(reason) = checks.usage_holds() {
        return idle(reason);
    }
    let zones = &keep_busy.value.zones;
    let mut off = off(db)?;
    off.extend(down(db, factory)?.into_iter().map(|(name, _)| name));
    // The first reason of an item's own, which the line names when every item waits.
    let mut first = None;
    // The first cooldown, which the line names when no item has a reason of its own.
    let mut cooldown = None;
    for pool in in_order(db, factory, runner, &off, &keep_busy.value.pools)? {
        for item in items(db, &pool.name)? {
            match skipped(db, zones, pool, &item)? {
                Some(Skip::Cooldown(reason)) => {
                    cooldown.get_or_insert(reason);
                    continue;
                }
                Some(Skip::Other(_)) => continue,
                None => {}
            }
            let Some(zone) = picked_zone(db, zones, &item)? else {
                return idle(format!("the read of who set {}'s zone failed", item.key));
            };
            let Some(run) = zones.run(zone) else {
                continue;
            };
            // A green item read as yellow may run another workflow, with a task of its subject.
            if subject_skip(db, &item, Some(run))?.is_some() {
                continue;
            }
            let mut data = request(factory, &item, pool.band(), zone, run);
            // Only the runner that picked it claims it, so its own checks are the ones that held.
            if factory.runners.len() > 1 {
                data["runner"] = json!(pool.runner.as_deref().or(runner));
            }
            data["pool_item"] = json!(item.id);
            let labels: Labels = serde_json::from_value(data["labels"].clone()).unwrap_or_default();
            let agent = agent(factory, &data);
            let trigger = data["trigger"].as_str().unwrap_or_default();
            let start = Start {
                who: Who::Picked(&labels),
                trigger,
                lane: data["lane"].as_str(),
                band: Some(pool.band()),
                batch: None,
                harness: agent.map(|agent| &agent.harness),
                new_work: true,
                restarted: false,
                helper: false,
            };
            // A reason of the item's own, such as its full lane, passes to the next item. One that
            // holds every task stops the walk.
            match checks.waits(db, &start, || None)? {
                Some(wait) if wait.own => {
                    first.get_or_insert(wait.reason);
                    continue;
                }
                Some(wait) => return idle(wait.reason),
                None => {}
            }
            if let Some(reason) = room(agent) {
                return idle(reason);
            }
            let repo = data["repo"].as_str().or_else(|| {
                factory
                    .triggers
                    .get(trigger)
                    .and_then(|trigger| trigger.value.repo.as_deref())
            });
            if let Some(repo) = repo {
                let term = item.key.rsplit(':').next().unwrap_or(&item.key);
                let found = priory_runtime::runtime::pull_request_naming(repo, term);
                if let Err(error) = &found {
                    eprintln!("priory daemon: keep busy: {}: {error}", item.key);
                }
                if !matches!(found, Ok(None)) {
                    db.execute(
                        "UPDATE pool_items SET pull_request = ?3,
                           checked = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
                         WHERE pool = ?1 AND key = ?2",
                        params![
                            item.pool,
                            item.key,
                            found.as_ref().ok().and_then(Option::as_deref)
                        ],
                    )?;
                }
                match found {
                    Ok(None) => {}
                    Ok(Some(_)) => continue,
                    Err(error) => {
                        return idle(format!(
                            "the look for a pull request naming {} failed: {error}",
                            item.key
                        ));
                    }
                }
            }
            // One pick per filling request and release: a restart or a retry publishes the same id
            // again, and so does every runner of a shared pool, so the log keeps the first.
            let releases: i64 = db.query_row(
                "SELECT count(*) FROM pool_claims
                 WHERE pool = ?1 AND key = ?2 AND item = ?3 AND released = 1",
                params![item.pool, item.key, item.id],
                |row| row.get(0),
            )?;
            let mut name = format!("keep-busy:{}:{}", item.pool, item.id);
            if releases > 0 {
                name = format!("{name}:{releases}");
            }
            let id = uuid::Uuid::new_v5(&IDS, name.as_bytes());
            let message = Message::new(TASK_REQUESTED, data)
                .id(id)
                .subject(item.key.clone());
            let tx = db.transaction()?;
            tx.execute(
                "INSERT OR IGNORE INTO pool_picks (id, pool, key) VALUES (?1, ?2, ?3)",
                params![id.to_string(), item.pool, item.key],
            )?;
            tx.execute(
                "INSERT OR IGNORE INTO pool_pick_zones (pick, zone) VALUES (?1, ?2)",
                params![id.to_string(), item.zone],
            )?;
            for table in ["pool_items", "pool_reads"] {
                tx.execute(
                    &format!("DELETE FROM {table} WHERE pool = ?1 AND key = ?2"),
                    params![item.pool, item.key],
                )?;
            }
            crate::runners::send(&tx, &message)?;
            tx.commit()?;
            return Ok(Some(Pass::Picked(item.key)));
        }
    }
    idle(
        first
            .or(cooldown)
            .unwrap_or_else(|| "every item is skipped: `priory pools` says why".into()),
    )
}

const IDS: uuid::Uuid = uuid::Uuid::from_u128(0x5e0d_8a1c_37f2_4b9e_a6c4_19d2_7f30_b8e5);

/// The latest picks of `pools` pools, newest first, which the weighted pools' order reads.
pub(crate) fn window(pools: usize) -> String {
    format!(
        "SELECT pool FROM pool_claims WHERE pool IN ({}) ORDER BY rowid DESC LIMIT {}",
        vec!["?"; pools].join(", "),
        crate::pool_weights::WINDOW
    )
}

/// The pools this runner picks and that are not `off` or down, in the order the picker walks them:
/// the weighted pools by how far each is behind its part of the last 20 picks of the weighted
/// pools this runner walks, by every runner, and the pools without weight in the file's order
/// around them.
pub(super) fn in_order<'f>(
    db: &Connection,
    factory: &Factory,
    runner: Option<&str>,
    off: &[String],
    pools: &'f [Pool],
) -> rusqlite::Result<Vec<&'f Pool>> {
    let here: Vec<&Pool> = pools
        .iter()
        .filter(|pool| mine(factory, pool, runner) && !off.contains(&pool.name))
        .collect();
    let weighted: Vec<&str> = here
        .iter()
        .filter(|pool| pool.weight.is_some())
        .map(|pool| pool.name.as_str())
        .collect();
    let recent: Vec<usize> = if weighted.is_empty() {
        Vec::new()
    } else {
        db.prepare(&window(weighted.len()))?
            .query_map(rusqlite::params_from_iter(&weighted), |row| {
                row.get::<_, String>(0)
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .iter()
            .filter_map(|name| here.iter().position(|pool| pool.name == *name))
            .collect()
    };
    let weights: Vec<Option<u32>> = here.iter().map(|pool| pool.weight).collect();
    Ok(crate::pool_weights::order(&weights, &recent)
        .into_iter()
        .map(|at| here[at])
        .collect())
}
