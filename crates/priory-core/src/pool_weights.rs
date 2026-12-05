//! The order the keep-busy picker walks its pools in, from their weights and recent picks.

/// How many of the latest picks of the weighted pools the order reads.
pub(crate) const WINDOW: usize = 20;

/// How much a pick counts for each pick after it. A pick fades instead of leaving the window at
/// once, so a burst does not come back 20 picks later.
const FADE: f64 = 0.9;

/// The order to walk pools of `weights` in, as their indexes. `recent` holds the pools of the
/// window's picks, newest first, and only weighted pools' picks. The weighted pools take the place
/// of the first one: the furthest behind its weighted part goes first, ties in the given order.
/// The pools without weight keep their order around them. An empty window keeps the given order.
pub(crate) fn order(weights: &[Option<u32>], recent: &[usize]) -> Vec<usize> {
    let weighted: Vec<usize> = (0..weights.len())
        .filter(|at| weights[*at].is_some())
        .collect();
    let Some(&first) = weighted.first() else {
        return (0..weights.len()).collect();
    };
    let mut group = weighted.clone();
    if !recent.is_empty() {
        let weight = |at: usize| f64::from(weights[at].unwrap_or(0));
        let mut taken = vec![0.0; weights.len()];
        let (mut counted, mut fade) = (0.0, 1.0);
        for at in recent.iter().take(WINDOW) {
            taken[*at] += fade;
            counted += fade;
            fade *= FADE;
        }
        let total: f64 = weighted.iter().map(|at| weight(*at)).sum();
        // The part each pool would be short of after one more pick, as smooth weighted round robin.
        let behind = |at: usize| weight(at) * (counted + 1.0) - taken[at] * total;
        group.sort_by(|a, b| behind(*b).total_cmp(&behind(*a)));
    }
    let unweighted = |at: &usize| weights[*at].is_none();
    (0..first)
        .filter(unweighted)
        .chain(group)
        .chain((first..weights.len()).filter(unweighted))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pools of `steps` picks, each the first pool in order that `pickable` at that step.
    fn picks(
        weights: &[Option<u32>],
        steps: usize,
        pickable: impl Fn(usize, usize) -> bool,
    ) -> Vec<usize> {
        let mut recent: Vec<usize> = Vec::new();
        let mut picked = Vec::new();
        for step in 0..steps {
            let Some(pool) = order(weights, &recent)
                .into_iter()
                .find(|pool| pickable(step, *pool))
            else {
                continue;
            };
            picked.push(pool);
            if weights[pool].is_some() {
                recent.insert(0, pool);
                recent.truncate(WINDOW);
            }
        }
        picked
    }

    fn count(picked: &[usize], pool: usize) -> usize {
        picked.iter().filter(|at| **at == pool).count()
    }

    #[test]
    fn weights_of_two_and_one_give_two_picks_in_three() {
        let picked = picks(&[Some(2), Some(1)], 300, |_, _| true);

        assert_eq!((count(&picked, 0), count(&picked, 1)), (200, 100));
        for window in picked.windows(WINDOW) {
            assert!(count(window, 1).abs_diff(7) <= 1, "{window:?}");
        }
    }

    #[test]
    fn three_weights_split_the_picks_by_their_proportions() {
        let picked = picks(&[Some(1), Some(2), Some(3)], 600, |_, _| true);

        assert_eq!([0, 1, 2].map(|pool| count(&picked, pool)), [100, 200, 300]);
    }

    #[test]
    fn an_empty_window_keeps_the_given_order() {
        assert_eq!(order(&[Some(1), Some(5), Some(3)], &[]), [0, 1, 2]);
        assert_eq!(order(&[None, Some(1), Some(5), None], &[]), [0, 1, 2, 3]);
    }

    #[test]
    fn a_pool_without_weight_waits_for_the_weighted_pools_above_it() {
        let picked = picks(&[Some(1), Some(1), None], 40, |_, _| true);
        assert_eq!(count(&picked, 2), 0);

        let empty = picks(&[Some(1), Some(1), None], 6, |_, pool| pool == 2);
        assert_eq!(empty, [2; 6]);
    }

    #[test]
    fn a_pool_without_weight_above_the_weighted_pools_goes_first() {
        assert_eq!(order(&[None, Some(1), Some(3)], &[2, 2, 2]), [0, 1, 2]);
        assert_eq!(order(&[None, Some(1), Some(3)], &[1, 1, 1]), [0, 2, 1]);
    }

    #[test]
    fn an_empty_pool_gives_its_turn_away_and_takes_at_most_its_part_back() {
        let picked = picks(&[Some(1), Some(1)], 120, |step, pool| {
            pool == 0 || step >= 40
        });

        assert_eq!(picked[..40], [0; 40]);
        let burst = picked[40..].iter().take_while(|pool| **pool == 1).count();
        assert!((1..=WINDOW / 2).contains(&burst), "{burst}");
        let settled = &picked[80..];
        assert_eq!((count(settled, 0), count(settled, 1)), (20, 20));
        assert!(
            settled.windows(2).all(|pair| pair[0] != pair[1]),
            "{settled:?}"
        );
    }

    #[test]
    fn a_weighted_pool_alone_keeps_its_place() {
        assert_eq!(order(&[None, Some(4), None], &[1, 1, 1]), [0, 1, 2]);
        let picked = picks(&[Some(4), None], 10, |_, _| true);
        assert_eq!(picked, [0; 10]);
    }
}
