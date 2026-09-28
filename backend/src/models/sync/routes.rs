use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use uuid::Uuid;

use super::{PreviewRequest, ProgressCounting, Resolver, Rules, Selection, policy};
use crate::models::catalog::{Field, Profile};

pub(crate) fn compatible(input: &Field, output: &Field) -> bool {
    input == output || matches!(output, Field::Progress { .. })
}

pub(crate) fn possible(
    sources: &[Uuid],
    profiles: &BTreeMap<Uuid, Profile>,
    destination: &Profile,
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
                    .any(|input| compatible(&input.field, &out.field))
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
        match profiles
            .get(id)
            .and_then(|profile| possible(&draft.request.sources, profiles, profile))
        {
            Some(false) => {
                return Err(format!(
                    "Unsupported direction for {id}: a counter alone cannot establish individual completion"
                ));
            }
            None if draft.enabled && !draft.review => {
                return Err(
                    "Verify source and destination capabilities before enabling unattended writes"
                        .into(),
                );
            }
            _ => {}
        }
    }
    Ok(())
}

pub fn validate_routes<'a, Key: Copy + Ord>(
    policies: impl IntoIterator<Item = (&'a PreviewRequest, bool)>,
    native: impl Fn(Uuid) -> Option<Key>,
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
            if !destinations.insert(destination) {
                return Err("two enabled policies would write the same data to a catalog");
            }
        }
        for &source in &sources {
            edges.entry(source).or_default().extend(&receivers);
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
        if !draft.enabled {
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
        Field::Completed,
        Field::Progress {
            axis: String::new(),
        },
    ];
    let mut routes = Vec::new();
    for output in &fields {
        for input in &fields {
            if compatible(input, output) {
                routes.push(json!({"data":Selection::Progress,"read":json!(input)["kind"],"write":json!(output)["kind"]}));
            }
        }
    }
    json!({
        "rules":Rules::default(), "selections":policy::selections(),
        "progressCounting": ProgressCounting::default(), "routes":routes,
        "resolvers":{"progress":[Resolver::Union, Resolver::Precedence, Resolver::Latest]}
    })
}
