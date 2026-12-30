//! MultiNozzleUtils.cpp filament transport and slicer estimates.
use crate::{Status, grouping::ChangeTimes};
use std::collections::BTreeMap;

impl Status {
    pub fn mount(&mut self, nozzle: usize, filament: usize, extruder: usize) {
        self.loaded.insert(nozzle, filament);
        self.nozzle.insert(extruder, nozzle);
    }

    /// Unloading filament does not unmount the nozzle.
    pub fn clear_nozzle(&mut self, nozzle: usize) {
        self.loaded.remove(&nozzle);
    }
}

#[derive(Clone, Copy)]
enum Location {
    Selector,
    Extruder(usize),
}

impl ChangeTimes {
    /// Return (actual, sliced) seconds for (filament, nozzle) changes.
    /// Unlike grouping's fixed assignment, an AMS inlet may serve several heads.
    pub fn transport(
        &self,
        changes: impl IntoIterator<Item = (usize, usize)>,
        groups: &BTreeMap<usize, usize>,
        heads: &BTreeMap<usize, usize>,
    ) -> (f64, f64) {
        let mut changes = changes.into_iter().peekable();
        let mut sliced_status = Status::default();
        let (mut actual, mut sliced) = (0., 0.);
        let load = self.standard_load - self.selector_load;
        let unload = self.standard_unload - self.selector_unload;
        let preload = |group: usize| self.preload.get(group) == Some(&true);
        // At most one filament per inlet is outside the AMS at a time.
        let mut occupied = BTreeMap::new();
        let mut loaded = BTreeMap::new();
        while let Some((f, n)) = changes.next() {
            let (Some(&head), Some(&group)) = (heads.get(&n), groups.get(&f)) else { continue };
            let mounted = sliced_status.nozzle.get(&head);
            if mounted != Some(&n) || sliced_status.loaded.get(&n) != Some(&f) {
                if mounted.is_some_and(|m| sliced_status.loaded.contains_key(m)) {
                    sliced += f64::from(self.standard_unload);
                }
                sliced += f64::from(self.standard_load);
            }
            sliced_status.mount(n, f, head);

            // Free the requested inlet, including filament in a different head.
            let mut incoming = None;
            if let Some((other, location)) = occupied.remove(&group) {
                if other == f {
                    incoming = Some(location);
                } else {
                    actual += f64::from(match location {
                        Location::Selector => unload,
                        Location::Extruder(e) => {
                            loaded.remove(&e);
                            self.selector_unload + unload
                        }
                    });
                }
            }
            // Retract the previous filament while staging the requested one.
            if let Some(old) = loaded.remove(&head).filter(|&old| old != f)
                && matches!(occupied.get(&groups[&old]), Some((other, Location::Extruder(_))) if *other == old)
            {
                let previous = groups[&old];
                let retract = if preload(previous) && previous != group {
                    occupied.insert(previous, (old, Location::Selector));
                    self.selector_unload
                } else {
                    occupied.remove(&previous);
                    self.selector_unload + unload
                };
                let stage = if incoming.is_none() && previous != group && preload(group) {
                    incoming = Some(Location::Selector);
                    load
                } else {
                    0.
                };
                actual += f64::from(retract.max(stage));
            }
            let feed = match incoming {
                None => load + self.selector_load,
                Some(Location::Selector) => self.selector_load,
                Some(Location::Extruder(_)) => 0.,
            };
            loaded.insert(head, f);
            occupied.insert(group, (f, Location::Extruder(head)));
            // A lookahead load can overlap feeding the current extruder.
            let mut stage = 0.;
            if let Some(&(next, _)) = changes.peek()
                && let Some(&g) = groups.get(&next)
                && preload(g)
                && let std::collections::btree_map::Entry::Vacant(slot) = occupied.entry(g)
            {
                slot.insert((next, Location::Selector));
                stage = load;
            }
            actual += f64::from(feed.max(stage));
        }
        (actual, sliced)
    }
}

#[test]
fn independent_ams_groups_share_a_nozzle() {
    // test_toolordering_nozzle_group.cpp:592
    let mut times =
        ChangeTimes { selector_load: 1., selector_unload: 1., standard_load: 3., standard_unload: 2., preload: vec![] };
    let simulate =
        |times: &ChangeTimes| times.transport([(0, 0), (1, 0), (0, 0)], &[(0, 0), (1, 1)].into(), &[(0, 0)].into());
    assert_eq!(simulate(&times), (13., 13.));
    times.preload = vec![true, true];
    assert_eq!(simulate(&times), (7., 13.));
    assert_eq!(times.transport([(0, 0)], &Default::default(), &[(0, 0)].into()), (0., 0.));
}

#[test]
fn clearing_a_nozzle_leaves_it_mounted() {
    let mut status = crate::Status::default();
    status.mount(2, 5, 1);
    assert_eq!(status.loaded[&2], 5);
    status.clear_nozzle(2);
    assert!(!status.loaded.contains_key(&2));
    assert_eq!(status.nozzle[&1], 2);
}

#[test]
fn filament_already_unloaded_at_another_head() {
    let times =
        ChangeTimes { selector_load: 2., selector_unload: 1., standard_load: 4., standard_unload: 2., preload: vec![] };
    // Filament 0 moved to head 1, then retracted there. The last change
    // must not unload it again just because head 0 last used it.
    assert_eq!(
        times.transport([(0, 0), (0, 1), (1, 1), (2, 0)], &[(0, 0), (1, 0), (2, 1)].into(), &[(0, 0), (1, 1)].into()),
        (14., 20.)
    );
}
