use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use uuid::Uuid;

use super::{PreviewRequest, ProgressCounting, Rules, Selection, policy};
use crate::models::catalog::{Field, Profile};

pub(crate) fn channel(field: &Field) -> Option<Selection> {
    Some(match field {
        Field::Progress { .. } | Field::Completed => Selection::Progress,
        Field::Completions => Selection::Completions,
        Field::Note => Selection::Notes,
        Field::Status => Selection::Status,
        Field::Rating => Selection::Rating,
        Field::Started | Field::Finished => Selection::Dates,
        Field::NamedCount { .. } | Field::NamedFlag { .. } => return None,
    })
}

pub(crate) fn compatible(data: Selection, input: &Field, output: &Field) -> bool {
    channel(output) == Some(data)
        && (input == output
            || matches!(
                (input, output),
                (
                    Field::Completed | Field::Progress { .. },
                    Field::Progress { .. }
                )
            ))
}

pub(crate) fn possible(
    sources: &[Uuid],
    profiles: &BTreeMap<Uuid, Profile>,
    destination: &Profile,
    data: Selection,
) -> Option<bool> {
    if destination.maximum_writes == 0 {
        return Some(false);
    }
    let mut missing = false;
    for id in sources {
        let Some(source) = profiles.get(id) else {
            missing = true;
            continue;
        };
        if destination
            .capability_profiles
            .iter()
            .flat_map(|profile| &profile.fields)
            .filter(|field| field.writable)
            .any(|out| {
                source
                    .capability_profiles
                    .iter()
                    .flat_map(|profile| &profile.fields)
                    .any(|input| compatible(data, &input.field, &out.field))
            })
        {
            return Some(true);
        }
    }
    (!missing).then_some(false)
}

pub(crate) fn validate_support(
    draft: &super::PolicyDraft,
    profiles: &BTreeMap<Uuid, Profile>,
) -> Result<(), String> {
    if draft.enabled
        && !draft.review
        && draft
            .request
            .sources
            .iter()
            .any(|id| !profiles.contains_key(id))
    {
        return Err("Verify all source capabilities before enabling unattended writes".into());
    }
    for id in &draft.request.destinations {
        for selected in &draft.request.selections {
            match profiles.get(id).and_then(|profile| {
                possible(&draft.request.sources, profiles, profile, selected.data)
            }) {
                Some(false) => {
                    return Err(format!(
                        "Unsupported {:?} direction for {id}: {}",
                        selected.data,
                        if selected.data == Selection::Progress {
                            "a counter alone cannot establish individual completion"
                        } else {
                            "no compatible input and writable field"
                        }
                    ));
                }
                None if draft.enabled && !draft.review => return Err(
                    "Verify source and destination capabilities before enabling unattended writes"
                        .into(),
                ),
                _ => {}
            }
        }
    }
    Ok(())
}

pub fn validate_routes<'a, 'effects, Key: Copy + Ord>(
    policies: impl IntoIterator<Item = (&'a PreviewRequest, bool)>,
    native: impl Fn(Uuid) -> Option<Key>,
    effects: impl Fn(Key, Selection) -> &'effects [Selection],
) -> Result<(), &'static str> {
    let mut destinations = BTreeSet::new();
    let mut edges = BTreeMap::<_, BTreeSet<_>>::new();
    for (policy, enabled) in policies {
        let sources = policy
            .sources
            .iter()
            .copied()
            .filter_map(&native)
            .collect::<BTreeSet<_>>();
        let mut receivers = BTreeSet::new();
        for destination in policy.destinations.iter().copied().filter_map(&native) {
            if !receivers.insert(destination) {
                return Err("choose only one destination for each native catalog");
            }
        }
        if !sources.is_disjoint(&receivers) {
            return Err("the same native catalog cannot occupy both roles");
        }
        if !enabled {
            continue;
        }
        for &destination in &receivers {
            let mut written = BTreeSet::new();
            for selected in &policy.selections {
                let mut operations = selected.data.operations(&policy.rules);
                for operation in operations.clone() {
                    operations.extend(effects(destination, operation));
                }
                for &source in &sources {
                    edges
                        .entry((selected.data, source))
                        .or_default()
                        .extend(operations.iter().map(|&operation| (operation, destination)));
                }
                written.extend(operations);
            }
            for operation in written {
                if !destinations.insert((operation, destination)) {
                    return Err("two enabled policies would write the same data to a catalog");
                }
            }
        }
    }
    validate_acyclic(&edges)
}

fn validate_acyclic<K: Copy + Ord>(edges: &BTreeMap<K, BTreeSet<K>>) -> Result<(), &'static str> {
    let mut indegree = BTreeMap::<_, usize>::new();
    for (source, targets) in edges {
        indegree.entry(*source).or_default();
        for target in targets {
            *indegree.entry(*target).or_default() += 1;
        }
    }
    let mut roots = indegree
        .iter()
        .filter_map(|(node, degree)| (*degree == 0).then_some(*node))
        .collect::<Vec<_>>();
    let mut visited = 0;
    while let Some(node) = roots.pop() {
        visited += 1;
        for target in edges.get(&node).into_iter().flatten() {
            let degree = indegree
                .get_mut(target)
                .expect("edge endpoints are counted");
            *degree -= 1;
            if *degree == 0 {
                roots.push(*target);
            }
        }
    }
    if visited != indegree.len() {
        return Err("the policies would feed data back into themselves");
    }
    Ok(())
}

pub(crate) fn validate_counting<'a, K: Ord>(
    policies: impl IntoIterator<Item = &'a super::PolicyDraft>,
    native: impl Fn(Uuid) -> Option<K>,
) -> Result<(), String> {
    let mut lossy = BTreeSet::new();
    let mut consumed = BTreeSet::new();
    for draft in policies {
        let request = &draft.request;
        if !draft.enabled
            || !request
                .selections
                .iter()
                .any(|s| s.data == Selection::Progress)
        {
            continue;
        }
        if request.progress_counting != ProgressCounting::Contiguous {
            lossy.extend(request.destinations.iter().copied().filter_map(&native));
        }
        if !draft.review {
            consumed.extend(request.sources.iter().copied().filter_map(&native));
        }
    }
    if !consumed.is_disjoint(&lossy) {
        return Err("Highest or cumulative progress can hide gaps. Require review before reusing that progress as a prefix.".into());
    }
    Ok(())
}

pub fn policy_contract() -> Value {
    let fields = [
        Field::Note,
        Field::Completed,
        Field::Progress {
            axis: String::new(),
        },
        Field::Rating,
        Field::Status,
        Field::Started,
        Field::Finished,
        Field::Completions,
    ];
    let selections = fields.iter().filter_map(channel).collect::<BTreeSet<_>>();
    let resolvers = selections
        .iter()
        .map(|data| (*data, data.resolvers()))
        .collect::<BTreeMap<_, _>>();
    let mut routes = Vec::new();
    for output in &fields {
        for input in &fields {
            if channel(output).is_some_and(|data| compatible(data, input, output)) {
                routes.push(json!({"data":channel(output),"read":json!(input)["kind"],"write":json!(output)["kind"]}));
            }
        }
    }
    let operations = |rules: Rules| {
        selections
            .iter()
            .map(|data| (*data, data.operations(&rules)))
            .collect::<BTreeMap<_, _>>()
    };
    json!({
        "rules":Rules::default(), "selections":policy::selections(),
        "progressCounting": ProgressCounting::default(), "resolvers":resolvers, "routes":routes,
        "onCreate":operations(Rules{create_entries:true, ..Rules::default()}),
        "onDerive":operations(Rules{derive_status:true, ..Rules::default()})
    })
}
