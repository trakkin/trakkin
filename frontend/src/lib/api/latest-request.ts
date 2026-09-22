export function latestRequest() {
  let current: AbortController | undefined;

  function cancel() {
    current?.abort();
    current = undefined;
  }

  return {
    cancel,
    start(...scopes: AbortSignal[]) {
      cancel();
      current = new AbortController();
      return scopes.length ? AbortSignal.any([current.signal, ...scopes]) : current.signal;
    },
  };
}
