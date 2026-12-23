import type { InstanceSettings, Setting, SettingChange } from "#/lib/api/generated/client.ts";

export type SectionProps = {
  settings: InstanceSettings;
  busy: boolean;
  onsave: (changes: SettingChange[]) => Promise<void>;
};

export function setting(options: Setting[], key: string) {
  const variable = `TRAKKIN_APP_${key}`;
  const option = options.find((entry) => entry.variable === variable);
  if (!option) throw new Error(`Missing setting ${variable}`);
  return option;
}
