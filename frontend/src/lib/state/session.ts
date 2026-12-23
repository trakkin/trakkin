import { derived, get, readonly, writable } from "svelte/store";
import type { Session } from "#/lib/api/generated/client.ts";

const state = writable<Session | undefined>();
export const session = readonly(state);
export const currentUser = derived(session, (value) => value?.user ?? null);

let active = true;
let requests = new AbortController();
let channel: BroadcastChannel | undefined;

export function noteActivity() {
  active = true;
}

export function consumeActivity() {
  const wasActive = active;
  active = false;
  return wasActive;
}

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

export function watchSignOut(base: string, onSignOut: () => void) {
  if (typeof BroadcastChannel === "undefined") return;
  const listener = new BroadcastChannel(`trakkin-session:${base}`);
  channel = listener;
  listener.onmessage = ({ data }) => {
    if (data === "logout" && !get(state)?.authenticationDisabled) onSignOut();
  };
  return () => {
    listener.close();
    channel = undefined;
  };
}

export function signedOut() {
  clearSession();
  channel?.postMessage("logout");
}
