//! How the processors are made up, from what the kernel says of each.

use std::collections::BTreeMap;

use crate::unix::Topology;

/// Each processor the system schedules on says which socket it's in and which
/// others share its core, which is where `lscpu` reads them from too.
pub(super) fn topology() -> Topology {
    let Ok(entries) = std::fs::read_dir("/sys/devices/system/cpu") else {
        return Topology::default();
    };
    let placed: Vec<(String, String)> = entries
        .filter_map(|entry| {
            let topology = entry.ok()?.path().join("topology");
            let read = |name: &str| std::fs::read_to_string(topology.join(name)).ok();
            let socket = read("physical_package_id")?;
            // Older kernels have the second name for the same list.
            let core = read("core_cpus_list").or_else(|| read("thread_siblings_list"))?;
            Some((socket.trim().to_string(), core.trim().to_string()))
        })
        .collect();
    topology_of(&placed)
}

/// Sockets, the cores of each and the threads of each core, from the socket every
/// processor is in and the list of processors sharing its core. The list tells
/// cores apart where their numbers don't, as on boards whose numbering starts
/// again for each kind of core. Where cores or sockets differ, as on a processor
/// that mixes kinds of core, it's the most any has, as `lscpu` says.
fn topology_of(placed: &[(String, String)]) -> Topology {
    let mut threads: BTreeMap<&(String, String), usize> = BTreeMap::new();
    for core in placed {
        *threads.entry(core).or_default() += 1;
    }
    let mut cores: BTreeMap<&String, usize> = BTreeMap::new();
    for (socket, _) in threads.keys() {
        *cores.entry(socket).or_default() += 1;
    }
    Topology {
        physicalcount: (!cores.is_empty()).then_some(cores.len()),
        cores: cores.values().max().copied(),
        threads: threads.values().max().copied(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(processors: &[(&str, &str)]) -> Vec<(String, String)> {
        let owned = |(socket, core): &(&str, &str)| ((*socket).to_string(), (*core).to_string());
        processors.iter().map(owned).collect()
    }

    #[test]
    fn sockets_cores_and_threads_are_counted_from_where_each_processor_is() {
        // Two sockets of two cores, each with two threads.
        let two_sockets = placed(&[
            ("0", "0,4"),
            ("0", "0,4"),
            ("0", "1,5"),
            ("0", "1,5"),
            ("1", "2,6"),
            ("1", "2,6"),
            ("1", "3,7"),
            ("1", "3,7"),
        ]);
        let topology = topology_of(&two_sockets);
        assert_eq!(topology.physicalcount, Some(2));
        assert_eq!(topology.cores, Some(2));
        assert_eq!(topology.threads, Some(2));

        // A small virtual host: one socket, four cores, no second threads.
        let small = placed(&[("0", "0"), ("0", "1"), ("0", "2"), ("0", "3")]);
        let topology = topology_of(&small);
        assert_eq!(
            (topology.physicalcount, topology.cores, topology.threads),
            (Some(1), Some(4), Some(1))
        );

        // Two cores with two threads and two with one, as mixed processors have.
        let mixed = placed(&[
            ("0", "0-1"),
            ("0", "0-1"),
            ("0", "2-3"),
            ("0", "2-3"),
            ("0", "4"),
            ("0", "5"),
        ]);
        let topology = topology_of(&mixed);
        assert_eq!(
            (topology.physicalcount, topology.cores, topology.threads),
            (Some(1), Some(4), Some(2))
        );

        // Eight cores of two kinds, each kind numbered from nought, so only the
        // lists tell them apart.
        let two_kinds = placed(&[
            ("0", "0"),
            ("0", "1"),
            ("0", "2"),
            ("0", "3"),
            ("0", "4"),
            ("0", "5"),
            ("0", "6"),
            ("0", "7"),
        ]);
        let topology = topology_of(&two_kinds);
        assert_eq!(
            (topology.physicalcount, topology.cores, topology.threads),
            (Some(1), Some(8), Some(1))
        );

        assert_eq!(topology_of(&[]), Topology::default());
    }
}
