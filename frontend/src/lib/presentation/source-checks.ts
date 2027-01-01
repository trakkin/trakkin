export type CheckSchedule = {
  automatic: boolean;
  intervalMinutes: number | undefined;
};

export function checkSchedule(source?: { intervalMinutes?: number | null }): CheckSchedule {
  return {
    automatic: !source || source.intervalMinutes != null,
    intervalMinutes: source?.intervalMinutes ?? 360,
  };
}

// Keep the typed interval while the switch is off. Only the API treats manual checks as null.
export function checkInterval(checks: CheckSchedule) {
  return checks.automatic ? checks.intervalMinutes : null;
}
