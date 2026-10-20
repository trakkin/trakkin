import type { Session } from "$/lib/api/generated/client";
import { derived, get, readonly, writable } from "svelte/store";

const state = writable<Session | undefined>();
export const session = readonly(state);
export const currentUser = derived(session, (value) => value?.user ?? null);

let requests = new AbortController();

export function sessionRequest() {
  return { user: get(state)?.user, signal: requests.signal };
}

export function setSession(value: Session | undefined) {
  const previous = get(state);
  if (
    !value ||
    value.user?.id !== previous?.user?.id ||
    value.authenticationDisabled !== previous?.authenticationDisabled
  ) {
    requests.abort();
    requests = new AbortController();
  }
  state.set(value);
}

export function clearSession() {
  const active = get(state);
  if (active?.user) setSession({ ...active, user: null });
}
