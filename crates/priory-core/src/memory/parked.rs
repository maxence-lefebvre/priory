use super::*;
use std::sync::mpsc;

/// How long a poll that asked to wait waits for its grant, well under the 10 s a command waits for
/// a reply.
const PARK: Duration = Duration::from_secs(5);

/// How many polls wait at once. Each holds a socket thread, so one past it is answered at once.
const MOST: usize = 64;

/// A poll whose reply waits for its grant.
struct Parked {
    grant: i64,
    reply: mpsc::Sender<String>,
    until: Instant,
}

thread_local! {
    static PARKED: RefCell<Vec<Parked>> = const { RefCell::new(Vec::new()) };
}

fn replied(reply: Result<String, String>) -> String {
    serde_json::to_string(&reply).expect("a result serializes")
}

/// Keeps the reply to a poll of `grant` that asked to wait, when `reply` says it waits, until its
/// grant is held or `PARK` passed. Gives `sender` back when the reply goes now.
pub(crate) fn park(
    grant: i64,
    reply: &str,
    sender: mpsc::Sender<String>,
) -> Option<mpsc::Sender<String>> {
    // A stopping daemon answers every line before it ends, so a poll waits no longer.
    if reply != replied(Ok(format!("{grant} waiting"))) || priory_runtime::runtime::stopping() {
        return Some(sender);
    }
    PARKED.with_borrow_mut(|parked| {
        if parked.len() >= MOST {
            return Some(sender);
        }
        parked.push(Parked {
            grant,
            reply: sender,
            until: priory_runtime::clock::stopwatch() + PARK,
        });
        None
    })
}

/// Answers every waiting poll as it stands, as a daemon that stops does before it closes its
/// socket: the command polls again, and its grant keeps its id over the restart.
pub(crate) fn release_all() {
    for poll in PARKED.take() {
        let _ = poll
            .reply
            .send(replied(Ok(format!("{} waiting", poll.grant))));
    }
}

/// Grants what fits, then answers each waiting poll whose grant is held or gone, or whose wait is
/// over. A pass and each memory line call it, so a freed grant reaches its waiter at once.
pub(crate) fn answer(db: &Connection, factory: &Factory, share: &Share) -> rusqlite::Result<()> {
    if PARKED.with_borrow(Vec::is_empty) {
        return Ok(());
    }
    // A room it cannot measure grants nothing, and each poll's wait still ends.
    let _measured = taken::with_daemon(|taken| admit_now(db, factory, share, taken))?;
    let parked = PARKED.take();
    let mut kept = Vec::new();
    for poll in parked {
        let state: Option<String> = db
            .prepare_cached("SELECT state FROM grants WHERE id = ?1")?
            .query_row([poll.grant], |row| row.get(0))
            .optional()?;
        let reply = match state.as_deref() {
            Some("held") => Ok(format!("{} held", poll.grant)),
            None => Err(format!("no memory grant {}", poll.grant)),
            Some(_) if priory_runtime::clock::stopwatch() >= poll.until => {
                Ok(format!("{} waiting", poll.grant))
            }
            Some(_) => {
                kept.push(poll);
                continue;
            }
        };
        let _ = poll.reply.send(replied(reply));
    }
    PARKED.with_borrow_mut(|parked| parked.extend(kept));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_poll_that_waits_is_answered_once_its_grant_is_held_and_one_that_is_held_at_once() {
        let db = state::memory();
        // This process holds it, so it stays, and it asks for more than any machine has.
        let pid = std::process::id();
        db.execute(
            "INSERT INTO grants (bytes, pid, started, command) VALUES (?1, ?2, ?3, 'build')",
            params![1i64 << 50, pid, start_time(pid)],
        )
        .unwrap();
        let (sender, replies) = mpsc::channel();
        let waiting = replied(Ok("1 waiting".to_owned()));
        let held = replied(Ok("1 held".to_owned()));
        assert!(
            park(1, &held, sender.clone()).is_some(),
            "a held reply goes now"
        );
        assert!(park(1, &waiting, sender).is_none());

        answer(
            &db,
            &Factory::default(),
            &Share::of(&Factory::default(), None),
        )
        .unwrap();
        assert!(replies.try_recv().is_err(), "it still waits");
        db.execute("UPDATE grants SET state = 'held'", []).unwrap();
        answer(
            &db,
            &Factory::default(),
            &Share::of(&Factory::default(), None),
        )
        .unwrap();

        assert_eq!(replies.try_recv(), Ok(held));
    }

    #[test]
    fn a_stop_answers_each_waiting_poll_as_it_stands() {
        let (sender, replies) = mpsc::channel();
        let waiting = replied(Ok("4 waiting".to_owned()));
        assert!(park(4, &waiting, sender).is_none());

        release_all();

        assert_eq!(replies.try_recv(), Ok(waiting));
        assert!(PARKED.with_borrow(Vec::is_empty));
    }
}
