/// A task's band rank, null for a band the factory no longer has.
macro_rules! rank {
    () => {
        "(SELECT rank FROM bands WHERE bands.name = tasks.band)"
    };
}

/// The rank a queued or ready task starts in under `[queue] age`: one band higher for each `every`
/// it has waited since it entered the queue, down to rank `top`. Null without an age.
macro_rules! aged {
    () => {
        "(SELECT CASE WHEN tasks.state IN ('queued', 'ready') AND bands.rank > aging.top
           THEN max(aging.top, bands.rank - max(0, CAST((julianday('now')
             - julianday(coalesce(tasks.changed, tasks.created))) * 86400 / aging.every AS INTEGER)))
           ELSE bands.rank END
         FROM bands JOIN aging WHERE bands.name = tasks.band)"
    };
}

/// Whether a task starts in a higher band than its own, by `[queue] age`.
macro_rules! moved_up {
    () => {
        concat!("coalesce(", aged!(), " < ", rank!(), ", 0)")
    };
}

/// Whether a task is a lead's or an investigator's that waits to start, which finishes the work of
/// a task that already ran. The triggers are `tools::LEAD_TRIGGER` and `consult::TRIGGER`.
macro_rules! helper {
    () => {
        "(tasks.trigger IN ('priory/lead', 'priory/consult') AND tasks.state IN ('queued', 'ready'))"
    };
}

/// A task's lane's `weight`, 1 when unset.
macro_rules! weight {
    () => {
        "coalesce((SELECT weight FROM lane_weights WHERE lane_weights.lane = tasks.lane), 1)"
    };
}

/// Whether `[queue] fair` orders a task: a queued or ready one that no person ordered.
macro_rules! fairly {
    () => {
        concat!(
            "CASE WHEN (tasks.position IS NULL OR ",
            moved_up!(),
            ") AND tasks.state IN ('queued', 'ready') THEN CASE (SELECT key FROM fairness)"
        )
    };
}

/// A task's place among the queued tasks no person ordered in its band and `$column`.
macro_rules! ahead {
    ($column:literal) => {
        concat!(
            "(SELECT count(*) FROM tasks AS ahead WHERE ahead.band IS tasks.band
    AND ahead.",
            $column,
            " IS tasks.",
            $column,
            " AND ahead.state IN ('queued', 'ready') AND ahead.position IS NULL
    AND coalesce(ahead.slot, ahead.id) < coalesce(tasks.slot, tasks.id))"
        )
    };
}

/// The order the queue starts tasks in: band, then a waiting lead's or investigator's task, then
/// a person's order, then age, where the waiting tasks of a Linear project trade places to follow
/// its milestones. A band the factory no longer has comes after the last one. A task that `[queue] age` moved up starts in the higher
/// band after the tasks a person ordered there. With `[queue] fair`, the tasks a person has not
/// ordered take turns between lanes or triggers before age: the oldest of each first, and among
/// those the one whose last run started longest ago, so one that never ran comes first. A lane of
/// `weight` W takes W turns: its W oldest tasks share a turn, and its run W runs back counts as
/// its last.
pub const START_ORDER: &str = concat!(
    "coalesce(",
    aged!(),
    ", ",
    rank!(),
    ", (SELECT count(*) FROM bands)), NOT ",
    helper!(),
    ", ",
    moved_up!(),
    " OR tasks.position IS NULL, iif(",
    moved_up!(),
    ", NULL, tasks.position),
  ",
    fairly!(),
    " WHEN 'lane' THEN ",
    ahead!("lane"),
    " / ",
    weight!(),
    " WHEN 'trigger' THEN ",
    ahead!("trigger"),
    " END END,
  ",
    fairly!(),
    " WHEN 'lane' THEN (SELECT id FROM (SELECT runs.id, row_number() OVER (ORDER BY runs.id DESC) AS n
      FROM tasks AS served JOIN runs ON runs.task = served.id
      WHERE served.band IS tasks.band AND served.lane IS tasks.lane) WHERE n = ",
    weight!(),
    ")
    WHEN 'trigger' THEN (SELECT max(runs.id) FROM tasks AS served JOIN runs ON runs.task = served.id
      WHERE served.band IS tasks.band AND served.trigger IS tasks.trigger) END END,
  coalesce(tasks.slot, tasks.id), tasks.id"
);

/// The band `[queue] age` moved a queued or ready task up to, null when it starts in its own.
pub const AGED_BAND: &str = concat!(
    "(SELECT name FROM bands WHERE rank = ",
    aged!(),
    " AND ",
    moved_up!(),
    ")"
);
