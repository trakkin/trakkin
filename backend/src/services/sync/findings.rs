use uuid::Uuid;

use crate::models::{
    catalog::{ContentAddress, Item},
    sync::{FindingKind, FindingRecord, Findings},
};

impl Findings {
    pub(super) fn item(
        &mut self,
        kind: FindingKind,
        library_id: Uuid,
        item: &Item,
        detail: Option<String>,
    ) {
        self.push(
            kind,
            Some(library_id),
            FindingRecord {
                title: Some(item.title.clone()),
                item_key: Some(item.key.clone()),
                reference: item.references().next().map(str::to_owned).or_else(|| {
                    item.addresses.iter().find_map(|address| {
                        let ContentAddress::Selection { selection } = address else {
                            return None;
                        };
                        super::coverage::address_unit(address).map(|_| selection.clone())
                    })
                }),
                detail,
            },
        );
    }
}
