import { getLocalTimeZone } from "@internationalized/date";
import type { DateRange } from "@trakkin/svelte";

export function dateBounds(range: DateRange, timeZone = getLocalTimeZone()) {
  return {
    from: range.start.toDate(timeZone).getTime(),
    until: range.end.add({ days: 1 }).toDate(timeZone).getTime(),
  };
}
