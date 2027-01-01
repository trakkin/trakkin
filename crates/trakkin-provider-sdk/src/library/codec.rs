use crate::wire::trakkin::library::v1 as wire;

crate::codec::outcomes! {
    wire::{DescribeResponse, describe_response} => wire::Profile;
    wire::{ListItemsResponse, list_items_response} => wire::ItemPage;
    wire::{GetItemsResponse, get_items_response} => wire::Items;
    wire::{LookupResponse, lookup_response} => wire::Matches;
    wire::{ListEventsResponse, list_events_response} => wire::EventPage;
    wire::{GetEventResponse, get_event_response} => wire::Event;
    wire::{WriteResponse, write_response} => wire::Writes;
}
