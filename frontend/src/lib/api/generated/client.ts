import { generatedFetch } from "#/lib/api/client.ts";
import { generatedEmptyFetch } from "#/lib/api/client.ts";
import { generatedBinaryFetch } from "#/lib/api/client.ts";
import { generatedNdjsonFetch } from "#/lib/api/client.ts";
import { generatedEventStreamFetch } from "#/lib/api/client.ts";
import { generatedTextFetch } from "#/lib/api/client.ts";
export interface Account {
  activeSessions: number;
  admin: boolean;
  disabled: boolean;
  id: string;
  lastSignInAt?: number | null;
  name: string;
  oidc: boolean;
  password: boolean;
}

export interface AccountAccess {
  disabled: boolean;
}

export type RunStatus = (typeof RunStatus)[keyof typeof RunStatus];

export const RunStatus = {
  queued: "queued",
  planning: "planning",
  previewed: "previewed",
  awaiting_review: "awaiting_review",
  applying: "applying",
  completed: "completed",
  failed: "failed",
  cancelled: "cancelled",
} as const;

export interface ActiveRun {
  id: string;
  status: RunStatus;
}

export interface Artwork {
  landscape: string | null;
  portrait: string | null;
  square: string | null;
}

export interface Activity {
  artwork: Artwork;
  connectionId?: string | null;
  connectionName?: string | null;
  id: string;
  itemKey?: string | null;
  kind: string;
  libraryId?: string | null;
  libraryName?: string | null;
  occurredAt: number;
  providerIcon: string | null;
  runId?: string | null;
  status: string;
  summary?: string | null;
  title: string;
  writeId?: string | null;
}

export type EventKind = (typeof EventKind)[keyof typeof EventKind];

export const EventKind = {
  started: "started",
  progressed: "progressed",
  completed: "completed",
} as const;

export interface Progress {
  axis: string;
  count: number;
}

export type Moment =
  | {
      kind: "instant";
      value: number;
    }
  | {
      kind: "date";
      value: string;
    };

export interface Event {
  id?: string | null;
  item?: string | null;
  kind: EventKind;
  progress?: Progress | null;
  references: string[];
  time: Moment;
}

export type Field =
  | {
      kind: "tracking";
    }
  | {
      kind: "named_flag";
      reference: string;
    }
  | {
      kind: "named_count";
      reference: string;
    }
  | {
      kind: "membership";
      list: string;
    }
  | {
      kind: "note";
    }
  | {
      kind: "completed";
    }
  | {
      kind: "completions";
    }
  | {
      axis: string;
      kind: "progress";
    }
  | {
      kind: "status";
    }
  | {
      kind: "rating";
    }
  | {
      kind: "started";
    }
  | {
      kind: "finished";
    };

export type Status = (typeof Status)[keyof typeof Status];

export const Status = {
  planning: "planning",
  active: "active",
  paused: "paused",
  dropped: "dropped",
  completed: "completed",
  repeating: "repeating",
} as const;

export type ItemValue =
  | {
      kind: "flag";
      value: boolean;
    }
  | {
      kind: "text";
      value: string;
    }
  | {
      kind: "count";
      value: number;
    }
  | {
      kind: "status";
      value: Status;
    }
  | {
      kind: "rating";
      value: string;
    }
  | {
      kind: "date";
      value: string;
    }
  | {
      kind: "instant";
      value: number;
    };

export interface FieldValue {
  changedAt?: number | null;
  field: Field;
  value: ItemValue | null;
}

export interface ProgressCounter {
  axis: string;
  field: string;
  reference: string;
  ticksPerUnit: number;
}

export interface ObservedField {
  after: FieldValue;
  afterCounter?: ProgressCounter | null;
  before?: FieldValue | null;
  beforeCounter?: ProgressCounter | null;
}

export interface ObservedChange {
  fields: ObservedField[];
  previousTracking?: boolean | null;
  tracking?: boolean | null;
}

export interface RatingScale {
  maximum: string;
  minimum: string;
  minimumExclusive: boolean;
  step: string;
}

export interface Contributor {
  changedAt?: number | null;
  destinationField?: Field | null;
  itemKey: string;
  matchedVia?: string | null;
  observation?: FieldValue | null;
  progressCounter?: ProgressCounter | null;
  rounded: boolean;
  scale?: RatingScale | null;
  source: string;
}

export type Channel = (typeof Channel)[keyof typeof Channel];

export const Channel = {
  progress: "progress",
  rating: "rating",
  status: "status",
  dates: "dates",
  completions: "completions",
  history: "history",
  membership: "membership",
  notes: "notes",
} as const;

export type LockMode = (typeof LockMode)[keyof typeof LockMode];

export const LockMode = {
  permanent: "permanent",
  until_sources_change: "until_sources_change",
} as const;

export interface Lock {
  baseline?: FieldValue | null;
  itemKey: string;
  mode: LockMode;
  value: FieldValue;
}

export interface MutationContract {
  atomic: boolean;
  checksRevision: boolean;
  deduplicatesOperations: boolean;
}

export type Operation = (typeof Operation)[keyof typeof Operation];

export const Operation = {
  update: "update",
  create: "create",
  append_event: "append_event",
  remove: "remove",
} as const;

export type WriteOrigin = (typeof WriteOrigin)[keyof typeof WriteOrigin];

export const WriteOrigin = {
  policy: "policy",
  edit: "edit",
  recovery: "recovery",
} as const;

export interface ProposedWrite {
  before: FieldValue[];
  contributors: Contributor[];
  derivedStatus: boolean;
  destination: string;
  effects: Channel[];
  events?: Event[];
  fields: FieldValue[];
  interpretation: string;
  itemKey: string;
  locks?: Lock[];
  mutation?: MutationContract | null;
  operation: Operation;
  origin: WriteOrigin;
  progressCounters?: ProgressCounter[];
  references: string[];
  title: string;
}

export interface ScanEvidence {
  itemCount: number;
  scanId: string;
}

export type FindingKind = (typeof FindingKind)[keyof typeof FindingKind];

export const FindingKind = {
  no_destination_match: "no_destination_match",
  progress_gap: "progress_gap",
  conflict: "conflict",
  precedence_fallback: "precedence_fallback",
  unsupported_direction: "unsupported_direction",
  safeguard: "safeguard",
  entry_creation_disabled: "entry_creation_disabled",
  unsupported_field: "unsupported_field",
  destination_unavailable: "destination_unavailable",
  lookup_failed: "lookup_failed",
  mapping_diagnostic: "mapping_diagnostic",
  identifier_conflict: "identifier_conflict",
  history_unsupported: "history_unsupported",
  locked: "locked",
  planning_failed: "planning_failed",
} as const;

export interface FindingSummary {
  count: number;
  kind: FindingKind;
  libraryId?: string | null;
}

export type RunTrigger = (typeof RunTrigger)[keyof typeof RunTrigger];

export const RunTrigger = {
  manual: "manual",
  source_change: "source_change",
  mapping_update: "mapping_update",
  policy_save: "policy_save",
  edit: "edit",
  recovery: "recovery",
} as const;

export type RunEvidenceWrites = { [key: string]: number };

export interface RunEvidence {
  findingCount: number;
  findings: FindingSummary[];
  policyId?: string | null;
  status: RunStatus;
  trigger: RunTrigger;
  writes: RunEvidenceWrites;
}

export type ActivityEvidence =
  | {
      data: Event;
      kind: "event";
    }
  | {
      data: ObservedChange;
      kind: "change";
    }
  | {
      data: ProposedWrite;
      kind: "write";
    }
  | {
      data: ScanEvidence;
      kind: "scan";
    }
  | {
      data: RunEvidence;
      kind: "run";
    };

export interface ActivityDetail {
  event: Activity;
  evidence?: ActivityEvidence | null;
}

export interface ActivityPage {
  events: Activity[];
  nextCursor?: string | null;
}

export interface Ancestor {
  key: string;
  title: string;
}

export type AttemptAction = (typeof AttemptAction)[keyof typeof AttemptAction];

export const AttemptAction = {
  check_again: "check_again",
  acknowledge: "acknowledge",
} as const;

export interface AuditEvent {
  action: string;
  actor: string;
  id: number;
  newValue?: string | null;
  occurredAt: number;
  previousValue?: string | null;
  requestId?: string | null;
  resource: string;
  status: number;
  target?: string | null;
}

export interface AuditPage {
  events: AuditEvent[];
  nextCursor?: number | null;
}

export interface Key {
  namespace: string;
  value: string;
}

export interface AuthenticationAccount {
  displayName: string;
  key: Key;
}

export type Signed64 = string;

export type HexBytes = string;

export type ConfigurationScalar =
  | {
      kind: "boolean";
      value: boolean;
    }
  | {
      kind: "integer";
      value: Signed64;
    }
  | {
      kind: "decimal";
      value: string;
    }
  | {
      kind: "text";
      value: string;
    }
  | {
      kind: "bytes";
      value: HexBytes;
    }
  | {
      kind: "timestamp_milliseconds";
      value: Signed64;
    };

export interface ConfigurationOption {
  displayName: string;
  value: ConfigurationScalar;
}

export type ConfigurationValueKind = (typeof ConfigurationValueKind)[keyof typeof ConfigurationValueKind];

export const ConfigurationValueKind = {
  text: "text",
  integer: "integer",
  decimal: "decimal",
  boolean: "boolean",
  timestamp: "timestamp",
  bytes: "bytes",
} as const;

export interface ConfigurationField {
  defaultValue?: ConfigurationScalar | null;
  displayName: string;
  key: string;
  options: ConfigurationOption[];
  optionsOnly: boolean;
  placeholder: string;
  required: boolean;
  secret: boolean;
  valueKind: ConfigurationValueKind;
}

export interface Term {
  name: string;
  namespace: string;
}

export interface AuthenticationMethod {
  displayName: string;
  fields: ConfigurationField[];
  interactions: Term[];
  key: string;
}

export interface AuthenticationPrompt {
  fields: ConfigurationField[];
  message: string;
  userCode: string;
  verificationUrl: string;
}

export type AuthenticationStatus = (typeof AuthenticationStatus)[keyof typeof AuthenticationStatus];

export const AuthenticationStatus = {
  waiting: "waiting",
  input_required: "input_required",
  completed: "completed",
  cancelled: "cancelled",
  expired: "expired",
  unsupported: "unsupported",
} as const;

export interface AuthenticationStep {
  accounts: AuthenticationAccount[];
  id: string;
  prompt?: AuthenticationPrompt | null;
  retryAfterMilliseconds?: number | null;
  status: AuthenticationStatus;
}

export interface AvailableProvider {
  providerId: string;
  versions: string[];
}

export interface CallbackEndpoint {
  path: string;
}

export interface ListProfile {
  autoConsumed: boolean;
  label: string;
  removable: boolean;
  semantic?: string | null;
}

export interface FieldProfile {
  clearable: boolean;
  field: Field;
  list?: ListProfile | null;
  noteLimit?: number | null;
  scale?: RatingScale | null;
  writable: boolean;
}

export interface CapabilityProfile {
  appendHistory: boolean;
  creatable: boolean;
  fields: FieldProfile[];
  id: string;
  removable: boolean;
}

export type ContentAddress =
  | {
      kind: "reference";
      reference: string;
    }
  | {
      kind: "selection";
      selection: string;
    }
  | (ProgressCounter & {
      kind: "counter";
    });

export interface Extent {
  axis: string;
  complete: boolean;
  count: number;
}

export type ScalarValue =
  | {
      kind: "boolean";
      value: boolean;
    }
  | {
      kind: "integer";
      value: number;
    }
  | {
      kind: "decimal";
      value: string;
    }
  | {
      kind: "text";
      value: string;
    }
  | {
      kind: "bytes";
      value: string;
    }
  | {
      kind: "timestamp_milliseconds";
      value: number;
    };

export interface MetadataField {
  label: string;
  values: ScalarValue[];
}

export interface State {
  fields: FieldValue[];
  revision?: string | null;
  tracked: boolean;
}

export type ItemMetadata = { [key: string]: MetadataField };

export interface Item {
  addresses: ContentAddress[];
  alternates: ContentAddress[];
  artwork: Artwork;
  capabilityProfile: string;
  extents: Extent[];
  key: string;
  metadata: ItemMetadata;
  order: number[];
  parent?: string | null;
  ratingScale?: RatingScale | null;
  state?: State | null;
  title: string;
}

export interface CatalogEntry {
  ancestors: Ancestor[];
  hasChildren: boolean;
  item: Item;
}

export interface CatalogEvent {
  event: Event;
  id: string;
}

export type FilterGroup = (typeof FilterGroup)[keyof typeof FilterGroup];

export const FilterGroup = {
  catalog: "catalog",
  identifiers: "identifiers",
  tracking: "tracking",
  metadata: "metadata",
} as const;

export type FilterArity = (typeof FilterArity)[keyof typeof FilterArity];

export const FilterArity = {
  none: "none",
  one: "one",
  pair: "pair",
  list: "list",
} as const;

export type FilterOperatorName = (typeof FilterOperatorName)[keyof typeof FilterOperatorName];

export const FilterOperatorName = {
  eq: "eq",
  ne: "ne",
  ct: "ct",
  ol: "ol",
  il: "il",
  ni: "ni",
  gt: "gt",
  ge: "ge",
  lt: "lt",
  le: "le",
  bt: "bt",
  nn: "nn",
  nl: "nl",
} as const;

export interface FilterOperator {
  arity: FilterArity;
  hint?: string | null;
  label: string;
  name: FilterOperatorName;
}

export interface FilterOption {
  label: string;
  value: string;
}

export type FilterType = (typeof FilterType)[keyof typeof FilterType];

export const FilterType = {
  text: "text",
  integer: "integer",
  decimal: "decimal",
  boolean: "boolean",
  date: "date",
  timestamp: "timestamp",
  bytes: "bytes",
} as const;

export interface CatalogFilter {
  group: FilterGroup;
  label: string;
  name: string;
  operators: FilterOperator[];
  options: FilterOption[];
  valueType: FilterType;
}

export interface CatalogPage {
  entries: CatalogEntry[];
  nextCursor?: string | null;
}

export interface ChangePassword {
  currentPassword: string;
  password: string;
}

export type Resolver = (typeof Resolver)[keyof typeof Resolver];

export const Resolver = {
  union: "union",
  precedence: "precedence",
  latest: "latest",
  maximum: "maximum",
  unanimous: "unanimous",
  merge: "merge",
} as const;

export interface ChannelRule {
  channel: Channel;
  resolver: Resolver;
}

export type Composition = (typeof Composition)[keyof typeof Composition];

export const Composition = {
  single: "single",
  ordered: "ordered",
  collective: "collective",
} as const;

export type ValueForm =
  | {
      kind: "exact";
      value: string;
    }
  | {
      kind: "range";
      lower: string;
      upper: string;
    }
  | {
      kind: "set";
      values: string[];
    };

export type PredicateForm = ValueForm & {
  name: string;
};

export interface SelectionForm {
  end: string;
  predicates: PredicateForm[];
  reference: string;
  start: string;
  target: string;
  weight: string;
}

export interface ExpressionForm {
  mode: Composition;
  selections: SelectionForm[];
}

export type Operator = (typeof Operator)[keyof typeof Operator];

export const Operator = {
  "<=>": "<=>",
  "=>": "=>",
  "!<=>": "!<=>",
  "!=>": "!=>",
} as const;

export interface StatementForm {
  left: ExpressionForm;
  operator: Operator;
  right: ExpressionForm;
}

export interface CheckMappingRequest {
  form?: StatementForm | null;
  text: string;
}

export interface Checkpoint {
  capturedAt: number;
  complete: boolean;
  id: string;
  providerVersion?: string | null;
  revision: number;
  runId?: string | null;
  scanId?: string | null;
}

export interface CheckpointPage {
  checkpoints: Checkpoint[];
  nextCursor?: string | null;
}

export interface ConfigurationValue {
  key: string;
  value: ConfigurationScalar;
}

export interface ConnectionChecks {
  automatic: boolean;
  timer: string | null;
}

export type ConnectionStatus = (typeof ConnectionStatus)[keyof typeof ConnectionStatus];

export const ConnectionStatus = {
  pending: "pending",
  ready: "ready",
  unavailable: "unavailable",
  disabled: "disabled",
} as const;

export interface Connection {
  checks: ConnectionChecks;
  createdAt: number;
  displayName: string;
  id: string;
  providerId: string;
  status: ConnectionStatus;
  updatedAt: number;
}

export interface ConnectionDeletionImpact {
  activeDiscoveryCount: number;
  authenticationSessionCount: number;
  connectionId: string;
  discoveryCount: number;
  libraryCount: number;
}

export type LibraryAvailability = (typeof LibraryAvailability)[keyof typeof LibraryAvailability];

export const LibraryAvailability = {
  available: "available",
  unavailable: "unavailable",
  removed: "removed",
} as const;

export interface ConnectionLibrary {
  accountDisplayName: string;
  accountId: string;
  availability: LibraryAvailability;
  displayName: string;
  icon: string | null;
  id: string;
  included: boolean;
  kind: Term;
}

export type ConnectionDirectoryEntry = Connection & {
  discoveryError?: string | null;
  icon: string | null;
  libraries: ConnectionLibrary[];
  providerIcon: string | null;
  providerName?: string | null;
  retryAt?: number | null;
};

export interface ConnectionDiscovery {
  cancelRequested: boolean;
  connectionId: string;
  createdAt: number;
  error?: string | null;
  finishedAt?: number | null;
  id: string;
  retryAt?: number | null;
  startedAt?: number | null;
  status: string;
  terminal: boolean;
}

export interface FieldProblem {
  code: string;
  message: string;
  path: string;
}

export interface ConnectionInspection {
  authenticationMethods: AuthenticationMethod[];
  configuredSecretKeys: string[];
  fieldProblems: FieldProblem[];
  fields: ConfigurationField[];
  settings: ConfigurationValue[];
}

export interface ContinueAuthenticationRequest {
  values: ConfigurationValue[];
}

export interface Coordinate {
  axis: string;
  value: string;
}

export interface SecretValue {
  key: string;
  value: HexBytes;
}

export interface CreateConnectionRequest {
  displayName: string;
  providerId: string;
  secrets: SecretValue[];
  settings: ConfigurationValue[];
}

export type ProviderPublisher =
  | {
      identities: string[];
      issuer: string;
      method: "keyless";
    }
  | {
      method: "public_key";
      pem: string;
    };

export interface CreateProviderSourceRequest {
  intervalMinutes?: number | null;
  publisher?: ProviderPublisher | null;
  repositoryUrl: string;
  trustExecution?: boolean;
}

export interface Credentials {
  password: string;
  username: string;
}

export interface DecideMappingRequest {
  expectedFingerprint: string;
  rejected: boolean;
}

export interface DeleteConnectionRequest {
  forget?: boolean;
}

export interface Edit {
  fields: FieldValue[];
  lock?: LockMode | null;
}

export interface EffectReceipt {
  channel: Channel;
  confirmed: boolean;
  event?: string | null;
  field?: Field | null;
}

export interface EventPage {
  events: CatalogEvent[];
  nextCursor?: string | null;
}

export interface ExpectedFingerprintRequest {
  expectedFingerprint: string;
}

export interface Finding {
  count: number;
  createdAt: number;
  id: string;
  kind: FindingKind;
  libraryId?: string | null;
  policyId?: string | null;
  runId: string;
  runName: string;
}

export interface FindingItem {
  detail?: string | null;
  itemKey?: string | null;
  position: number;
  reference?: string | null;
  title?: string | null;
}

export interface FindingItemPage {
  items: FindingItem[];
  nextCursor?: number | null;
}

export interface FindingPage {
  groups: Finding[];
  nextCursor?: string | null;
}

export interface IdentifierNamespace {
  items: number;
  namespace: string;
}

export interface IdentifierSettings {
  ignored: string[];
  namespaces: IdentifierNamespace[];
  preferred: string[];
}

export type ImageBody = Blob;

export type ProviderUpdatePolicy = (typeof ProviderUpdatePolicy)[keyof typeof ProviderUpdatePolicy];

export const ProviderUpdatePolicy = {
  manual: "manual",
  automatic: "automatic",
  pinned: "pinned",
} as const;

export interface InstallProviderRequest {
  indexDigest: string;
  providerId: string;
  sourceId: string;
  updatePolicy?: ProviderUpdatePolicy;
  version: string;
}

export type SettingSource = (typeof SettingSource)[keyof typeof SettingSource];

export const SettingSource = {
  default: "default",
  application: "application",
  environment: "environment",
} as const;

export interface Setting {
  defaultValue: string;
  source: SettingSource;
  value: string;
  variable: string;
}

export interface InstanceSettings {
  activeBindAddress: string;
  activePublicUrl?: string | null;
  authManaged: boolean;
  bindAddress?: string | null;
  bindAddressManaged: boolean;
  defaultBindAddress: string;
  embedded: boolean;
  options: Setting[];
  publicUrl?: string | null;
  publicUrlManaged: boolean;
  publicUrlRequired: boolean;
}

export interface ItemIdentifier {
  address: string;
  mapped: boolean;
  root: string;
}

export interface ItemIdentifiers {
  alternates: ItemIdentifier[];
  own: ItemIdentifier[];
}

export interface ItemMapping {
  mappingIds: string[];
  unitKey: string;
}

export interface ItemVersion {
  item: Item;
  observedAt: number;
  providerVersion?: string | null;
  retired: boolean;
  revision: number;
  scanId?: string | null;
  validUntil?: number | null;
  writeId?: string | null;
}

export interface ItemVersionPage {
  nextCursor?: string | null;
  versions: ItemVersion[];
}

export interface LibraryOperations {
  historyError?: string | null;
  historyPending: boolean;
  historyThrough?: number | null;
  lastCompleteAt?: number | null;
  libraryId: string;
  name: string;
  nextRetryAt?: number | null;
  oldestQueuedAt?: number | null;
  oldestUncertainAt?: number | null;
  quarantined: boolean;
  rateLimitedUntil?: number | null;
  restorePending: boolean;
}

export type Side = (typeof Side)[keyof typeof Side];

export const Side = {
  left: "left",
  right: "right",
} as const;

export interface Location {
  index: number;
  side: Side;
}

export interface LockFieldRequest {
  field: Field;
  mode: LockMode;
}

export type OpaqueJson = string;

export type LogEntryFields = { [key: string]: OpaqueJson };

export type LogEntrySpan = { [key: string]: OpaqueJson } | null;

export type LogEntrySpansItem = { [key: string]: OpaqueJson };

export interface LogEntry {
  cursor: string;
  fields: LogEntryFields;
  level: string;
  span?: LogEntrySpan;
  spans?: LogEntrySpansItem[];
  target: string;
  timestamp: string;
}

export interface LogPage {
  entries: LogEntry[];
  hasMoreAfter: boolean;
  hasMoreBefore: boolean;
}

export interface MappingCatalogItem {
  artwork: Artwork;
  connectionId: string;
  connectionName: string;
  direct: boolean;
  itemKey: string;
  libraryId: string;
  libraryName: string;
  reference: string;
  title: string;
}

export type MappingFieldRole = (typeof MappingFieldRole)[keyof typeof MappingFieldRole];

export const MappingFieldRole = {
  segment: "segment",
  ordinal: "ordinal",
} as const;

export interface MappingField {
  name: string;
  role: MappingFieldRole;
}

export interface MappingPart {
  fields: MappingField[];
  target: string;
}

export interface MappingIdentifier {
  parts: MappingPart[];
  reference: string;
}

export interface MappingEntry {
  artwork: Artwork;
  detail: string;
  identifiers: MappingIdentifier[];
  link: string | null;
  parts: MappingPart[];
  reference: string;
  title: string;
}

export type MappingCheckEntries = { [key: string]: MappingEntry };

export type Severity = (typeof Severity)[keyof typeof Severity];

export const Severity = {
  error: "error",
  warning: "warning",
} as const;

export interface MappingDiagnostic {
  location: Location | null;
  message: string;
  severity: Severity;
}

export interface MappingCheck {
  diagnostics: MappingDiagnostic[];
  entries: MappingCheckEntries;
  form: StatementForm | null;
  record: string | null;
}

export type MappingOperator = (typeof MappingOperator)[keyof typeof MappingOperator];

export const MappingOperator = {
  equivalence: "equivalence",
  implication: "implication",
} as const;

export interface MappingResult {
  canonicalRecord: string;
  canonicalStatement: string;
  catalogItems: MappingCatalogItem[];
  form: StatementForm;
  mappingId: string;
  metadata: string[];
  rejected: boolean;
  selectedSource: string;
  sources: string[];
}

export interface MappingPage {
  active: number;
  fingerprint: string;
  items: MappingResult[];
  nextCursor?: string | null;
  records: number;
  rejected: number;
}

export type MappingPositionContext = { [key: string]: string };

export type MappingPositionCoordinates = { [key: string]: string };

export interface MappingPosition {
  context: MappingPositionContext;
  coordinates: MappingPositionCoordinates;
  detail: string;
  label: string;
}

export interface MappingPositionPage {
  complete: boolean;
  nextCursor: string | null;
  rows: MappingPosition[];
}

export type MappingSourceKind = (typeof MappingSourceKind)[keyof typeof MappingSourceKind];

export const MappingSourceKind = {
  local: "local",
  git: "git",
} as const;

export interface MappingSource {
  branch?: string | null;
  cachedRecords: number;
  checkStartedAt?: number | null;
  consecutiveFailures: number;
  displayName: string;
  enabled: boolean;
  id: string;
  intervalMinutes?: number | null;
  kind: MappingSourceKind;
  lastCheckedAt?: number | null;
  lastError?: string | null;
  lastSuccessfulCheckAt?: number | null;
  lastUpdatedAt?: number | null;
  nextCheckAt?: number | null;
  priority: number;
  revision?: string | null;
  url?: string | null;
}

export interface MappingSources {
  fingerprint: string;
  sources: MappingSource[];
}

export interface MappingState {
  active: number;
  fingerprint: string;
  records: number;
  rejected: number;
}

export interface MembershipRoute {
  destination: string;
  destinationList: string;
  mirror?: boolean;
  source: string;
  sourceList: string;
}

export interface Notification {
  createdAt: number;
  dismissedAt?: number | null;
  href?: string | null;
  id: string;
  kind: string;
  message: string;
  readAt?: number | null;
  resolvedAt?: number | null;
  severity: string;
  title: string;
  updatedAt: number;
}

export type NotificationAction = (typeof NotificationAction)[keyof typeof NotificationAction];

export const NotificationAction = {
  read: "read",
  dismiss: "dismiss",
} as const;

export interface OidcClient {
  clientId: string;
  clientSecret?: string | null;
  issuer: string;
}

export interface OpenApiDocumentResponse {
  [key: string]: unknown;
}

export interface Operations {
  libraries: LibraryOperations[];
  mappingRevision: string;
}

export interface OrderMappingSourcesRequest {
  expectedFingerprint: string;
  sourceIds: string[];
}

export interface Release {
  updateAvailable: boolean;
  version: string;
}

export interface Overview {
  attention: string[];
  availableBytes?: number | null;
  databaseBytes?: number | null;
  embedded: boolean;
  latestRelease?: Release | null;
  pendingRestart: boolean;
  releaseCheckFailed: boolean;
  releaseCheckedAt?: number | null;
  runningWorkers: number;
  totalBytes?: number | null;
  uptimeSeconds: number;
  version: string;
  workers: number;
}

export interface Plan {
  findings: FindingSummary[];
  writes: ProposedWrite[];
}

export interface PlanCoverage {
  incremental: boolean;
  items: number;
}

export type ProgressCounting = (typeof ProgressCounting)[keyof typeof ProgressCounting];

export const ProgressCounting = {
  contiguous: "contiguous",
  highest: "highest",
  cumulative: "cumulative",
} as const;

export interface Rules {
  clearValues?: boolean;
  createEntries?: boolean;
  decreaseCompletions?: boolean;
  deriveStatus?: boolean;
  overwriteRatings?: boolean;
  regressStatus?: boolean;
  removeCompletion?: boolean;
  reviewRemovals?: boolean;
  startRepeats?: boolean;
}

export interface Route {
  channels?: ChannelRule[];
  destinations: string[];
  memberships?: MembershipRoute[];
  progressCounting?: ProgressCounting;
  rules?: Rules;
  sources: string[];
}

export interface PolicyDraft {
  enabled: boolean;
  name: string;
  review: boolean;
  route: Route;
}

export interface Policy {
  activeRun?: ActiveRun | null;
  draft: PolicyDraft;
  id: string;
  nextRunAt?: number | null;
  revision: number;
}

export interface PreviousProviderRelease {
  compatible: boolean;
  indexDigest: string;
  version: string;
}

export interface Problem {
  code: string;
  fieldProblems: FieldProblem[];
  message: string;
}

export interface WriteEffect {
  affects: Channel[];
  description: string;
}

export interface Profile {
  callbacks: boolean;
  capabilityProfiles: CapabilityProfile[];
  firstWatchOnly?: boolean;
  follow?: string | null;
  identityNamespaces?: string[];
  listEvents: boolean;
  lookupNamespaces: string[];
  maximumWrites: number;
  mutation?: MutationContract | null;
  scanIntervalSeconds?: number | null;
  writeEffects?: Partial<
    Record<"progress" | "rating" | "status" | "dates" | "completions" | "history" | "membership" | "notes", WriteEffect>
  >;
  writeEvents: boolean;
}

export type Protection = (typeof Protection)[keyof typeof Protection];

export const Protection = {
  until_sources_change: "until_sources_change",
  permanent: "permanent",
  none: "none",
} as const;

export interface ProviderUpdate {
  discoveredAt: number;
  version: string;
}

export interface Provider {
  availableUpdate?: ProviderUpdate | null;
  binaryDigest: string;
  description?: string | null;
  icon: string | null;
  indexDigest: string;
  installedAt: number;
  lastUpdateError?: string | null;
  name?: string | null;
  platform: string;
  previousRelease?: PreviousProviderRelease | null;
  providerId: string;
  publisher?: string | null;
  sourceId: string;
  updatePolicy: ProviderUpdatePolicy;
  updatedAt: number;
  version: string;
}

export interface ProviderInstallation {
  automatic: boolean;
  indexDigest: string;
  installedAt: number;
  publisher?: string | null;
  version: string;
}

export interface ProviderMaintainer {
  email?: string | null;
  name: string;
  url?: string | null;
}

export interface RetryAdvice {
  afterMilliseconds?: number | null;
  retryable: boolean;
}

export type ProviderProblem = Problem & {
  providerCode?: string | null;
  retry?: RetryAdvice | null;
};

export type ProviderReleaseCompatibility =
  (typeof ProviderReleaseCompatibility)[keyof typeof ProviderReleaseCompatibility];

export const ProviderReleaseCompatibility = {
  compatible: "compatible",
  unsupported_platform: "unsupported_platform",
  incompatible_protocol: "incompatible_protocol",
} as const;

export interface ProviderReleaseInspection {
  binaryDigest?: string | null;
  binarySize?: number | null;
  compatibility: ProviderReleaseCompatibility;
  description?: string | null;
  distributor?: string | null;
  documentationUrl?: string | null;
  homepageUrl?: string | null;
  icon: string | null;
  indexDigest: string;
  license?: string | null;
  maintainer?: ProviderMaintainer | null;
  manifestDigest?: string | null;
  metadataDigest?: string | null;
  name?: string | null;
  platform: string;
  platforms: string[];
  protocol: string;
  providerId: string;
  publishedAt?: number | null;
  publisher?: string | null;
  releaseNotesUrl?: string | null;
  repositoryUrl?: string | null;
  revision?: string | null;
  verificationError?: string | null;
  version: string;
}

export interface ProviderSource {
  availableProviders: AvailableProvider[];
  id: string;
  intervalMinutes?: number | null;
  lastCheckedAt?: number | null;
  lastError?: string | null;
  nextCheckAt?: number | null;
  publisher?: ProviderPublisher | null;
  repositoryUrl: string;
  revokedAt?: number | null;
  trustedAt: number;
}

export interface ProviderSourceChecks {
  intervalMinutes: number | null;
}

export type RecoveryTarget =
  | {
      id: string;
      kind: "run";
    }
  | {
      fields?: Field[] | null;
      key: string;
      kind: "item";
      libraryId: string;
      revision: number;
    }
  | {
      checkpoint: string;
      kind: "library";
      libraryId: string;
    };

export interface RecoveryRequest {
  includeRemovals?: boolean;
  protection?: Protection;
  target: RecoveryTarget;
}

export interface RenameConnectionRequest {
  displayName: string;
}

export interface ResetPassword {
  password: string;
}

export interface ResolveWriteRequest {
  action: AttemptAction;
  attempt: number;
  write: string;
}

export type ReviewDecision =
  | {
      action: "approve";
    }
  | {
      action: "confirm_removal";
    }
  | {
      action: "skip";
    }
  | {
      action: "skip_and_lock";
      mode: LockMode;
    };

export interface ReviewImpact {
  clearances: number;
  completionChanges: number;
  entries: number;
  entryRemovals: number;
  history: number;
  listRemovals: number;
  noteChanges: number;
  pending: number;
  ratingChanges: number;
  statusChanges: number;
  undated: number;
}

export interface ReviewRunRequest {
  decision: ReviewDecision;
  reviewToken: string;
  writes?: string[] | null;
}

export interface Run {
  createdAt: number;
  findingCount: number;
  id: string;
  name: string;
  policyId?: string | null;
  reviewToken: string;
  status: RunStatus;
  trigger: RunTrigger;
  writeCount: number;
}

export interface WriteGroup {
  artwork: Artwork;
  attention: number;
  count: number;
  destination: string;
  entries: number;
  parent: string;
  pending: number;
  title: string;
}

export type WriteStatus = (typeof WriteStatus)[keyof typeof WriteStatus];

export const WriteStatus = {
  review: "review",
  queued: "queued",
  dispatching: "dispatching",
  reading_back: "reading_back",
  applied: "applied",
  failed: "failed",
  uncertain: "uncertain",
  skipped: "skipped",
  blocked: "blocked",
  cancelled: "cancelled",
} as const;

export interface WriteDetail {
  artwork: Artwork;
  attempts: number;
  document: ProposedWrite;
  effectReceipts?: EffectReceipt[];
  error?: string | null;
  id: string;
  outcome?: string | null;
  position: Coordinate[];
  resolution?: string | null;
  sourcePosition: Coordinate[];
  status: WriteStatus;
  undated: boolean;
}

export interface RunDetail {
  coverage?: PlanCoverage | null;
  groups?: WriteGroup[];
  impact: ReviewImpact;
  mappingRevision?: string | null;
  nextWriteCursor?: string | null;
  route?: Route | null;
  run: Run;
  writes: WriteDetail[];
}

export interface RunPage {
  nextCursor?: string | null;
  runs: Run[];
}

export interface SaveMappingRequest {
  expectedFingerprint: string;
  record: string;
  replaces?: string | null;
}

export interface SaveMappingSourceRequest {
  branch: string;
  displayName: string;
  enabled: boolean;
  expectedFingerprint: string;
  intervalMinutes: number | null;
  url: string;
}

export type ScanStatus = (typeof ScanStatus)[keyof typeof ScanStatus];

export const ScanStatus = {
  queued: "queued",
  running: "running",
  complete: "complete",
  partial: "partial",
  failed: "failed",
} as const;

export interface Scan {
  confirmationsPending?: boolean | null;
  error?: string | null;
  historyError?: string | null;
  historyPending?: boolean | null;
  historyThrough?: number | null;
  id: string;
  itemCount: number;
  lastCompleteAt?: number | null;
  libraryId: string;
  retryAt?: number | null;
  status: ScanStatus;
}

export interface SecretPatch {
  key: string;
  value?: HexBytes | null;
}

export interface SelectConnectionLibrariesRequest {
  confirmSynchronizationImpact?: boolean;
  libraryIds: string[];
  scan?: boolean;
}

export interface User {
  admin: boolean;
  id: string;
  name: string;
}

export interface Session {
  authenticationDisabled: boolean;
  canDisableAuthentication: boolean;
  oidc: boolean;
  password: boolean;
  setupRequired: boolean;
  user?: User | null;
}

export interface SettingChange {
  value?: string | null;
  variable: string;
}

export interface SetupOidcRequest {
  client?: OidcClient | null;
  code: string;
}

export interface SetupPasswordRequest {
  code: string;
  credentials: Credentials;
}

export interface SignInRedirect {
  url: string;
}

export interface SignInSettings {
  clientId?: string | null;
  hasPassword: boolean;
  hasSecret: boolean;
  issuer?: string | null;
  managed: boolean;
  ownerLinked: boolean;
}

export interface StartAuthenticationRequest {
  method: string;
  values: ConfigurationValue[];
}

export interface StartRunRequest {
  preview: boolean;
}

export type TimelineFilter = (typeof TimelineFilter)[keyof typeof TimelineFilter];

export const TimelineFilter = {
  highlights: "highlights",
  all: "all",
  incoming: "incoming",
  review: "review",
  attention: "attention",
} as const;

export interface UpdateConnectionConfigurationRequest {
  secretPatches: SecretPatch[];
  settings: ConfigurationValue[];
}

export interface UpdateIdentifierSettingsRequest {
  ignored: string[];
  preferred: string[];
}

export type UpdateInstanceSettings =
  | {
      publicUrl: string | null;
    }
  | {
      bindAddress: string | null;
    }
  | {
      options: SettingChange[];
    };

export interface UpdateMappingSourceEnabledRequest {
  enabled: boolean;
  expectedFingerprint: string;
}

export interface UpdatePolicyRequest {
  policy: PolicyDraft;
  revision: number;
}

export interface UpdateProviderPolicyRequest {
  updatePolicy: ProviderUpdatePolicy;
}

export interface UpdateProviderReleaseRequest {
  indexDigest: string;
  version: string;
}

export interface UpdateProviderSourceTrustRequest {
  trusted: boolean;
}

export interface VerifySetupRequest {
  code: string;
}

export interface WritePage {
  nextCursor?: string | null;
  writes: WriteDetail[];
}

export type ListActivityParams = {
  filter?: TimelineFilter;
  cursor?: string;
  from?: number;
  until?: number;
};

export type ListAuditEventsParams = {
  cursor?: number;
  limit?: number;
  search?: string;
  resource?: string;
  failed?: boolean;
};

export type ListCheckpointsParams = {
  limit?: number;
  cursor?: string;
};

export type ListItemsParams = {
  parent?: string;
  descendants?: boolean;
  search?: string;
  filter?: string;
  limit?: number;
  cursor?: string;
};

export type ListItemEventsParams = {
  cursor?: string;
};

export type ListItemVersionsParams = {
  key?: string;
  limit?: number;
  search?: string;
  cursor?: string;
};

export type ListLogsParams = {
  before?: string;
  after?: string;
  limit?: number;
};

export type StreamLogsParams = {
  after?: string;
};

export type ListMappingsParams = {
  expectedFingerprint?: string;
  source?: string;
  search?: string;
  canonicalStatement?: string;
  mappingId?: string;
  operator?: MappingOperator;
  endpoint?: string;
  catalogOnly?: boolean;
  limit?: number;
  cursor?: string;
};

export type ListMappingEntriesParams = {
  search: string;
  libraryId?: string;
};

export type ListMappingPositionsParams = {
  reference: string;
  target: string;
  cursor?: string;
};

export type ListFindingsParams = {
  runId?: string;
  cursor?: string;
};

export type ListFindingItemsParams = {
  cursor?: number;
};

export type ListRunsParams = {
  policyId?: string;
  status?: RunStatus;
  cursor?: string;
};

export type ListRunWritesParams = {
  destination?: string;
  parent?: string;
  cursor?: string;
};

const getHeaders = (
  ...sources: (
    | RequestInit["headers"]
    | Record<string, string | number | boolean | bigint | readonly string[] | undefined>
  )[]
) => {
  const seen = new Set<string>();
  const layers: [string, string | readonly string[]][][] = [];
  for (const source of sources.reverse()) {
    if (!source) continue;
    const entries =
      source instanceof Headers
        ? source.entries()
        : Symbol.iterator in source
          ? Array.from(source as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string])
          : Object.entries<string | number | boolean | bigint | readonly string[] | undefined>(source);
    const layer: [string, string | readonly string[]][] = [];
    for (const [name, value] of entries) {
      if (value !== undefined && !seen.has(name.toLowerCase()))
        layer.push([name, typeof value === "object" ? value : String(value)]);
    }
    for (const [name] of layer) seen.add(name.toLowerCase());
    layers.push(layer);
  }
  return Object.fromEntries(layers.reverse().flat()) as Extract<RequestInit["headers"], Record<string, unknown>>;
};

const jsonRequestOptions = <Method extends string>(
  method: Method,
  body: unknown,
  headers: globalThis.Parameters<typeof getHeaders>[number],
) => ({
  method,
  headers: getHeaders({ "Content-Type": "application/json" }, headers),
  body: JSON.stringify(body),
});

export const getListActivityUrl = (params?: ListActivityParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0 ? `/api/v1/activity?${stringifiedParams}` : `/api/v1/activity`;
};

export const listActivity = async (
  params?: ListActivityParams,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ActivityPage> => {
  return generatedFetch<ActivityPage>(getListActivityUrl(params), {
    ...options,
    method: "GET",
  });
};

export const getGetActivityUrl = (eventId: string) => {
  return `/api/v1/activity/${encodeURIComponent(String(eventId))}`;
};

export const getActivity = async (
  eventId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ActivityDetail> => {
  return generatedFetch<ActivityDetail>(getGetActivityUrl(eventId), {
    ...options,
    method: "GET",
  });
};

export const getListAuditEventsUrl = (params?: ListAuditEventsParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0 ? `/api/v1/admin/audit?${stringifiedParams}` : `/api/v1/admin/audit`;
};

export const listAuditEvents = async (
  params?: ListAuditEventsParams,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<AuditPage> => {
  return generatedFetch<AuditPage>(getListAuditEventsUrl(params), {
    ...options,
    method: "GET",
  });
};

export const getGetServerOverviewUrl = () => {
  return `/api/v1/admin/overview`;
};

export const getServerOverview = async (options?: Parameters<typeof generatedFetch>[1]): Promise<Overview> => {
  return generatedFetch<Overview>(getGetServerOverviewUrl(), {
    ...options,
    method: "GET",
  });
};

export const getCheckReleaseUrl = () => {
  return `/api/v1/admin/release`;
};

export const checkRelease = async (options?: Parameters<typeof generatedFetch>[1]): Promise<Release> => {
  return generatedFetch<Release>(getCheckReleaseUrl(), {
    ...options,
    method: "POST",
  });
};

export const getSignInUrl = () => {
  return `/api/v1/auth/login`;
};

export const signIn = (credentials: Credentials, options?: Parameters<typeof generatedEmptyFetch>[1]) => {
  return generatedEmptyFetch<void>(getSignInUrl(), {
    ...options,
    ...jsonRequestOptions("POST", credentials, options?.headers),
  });
};

export const getSignOutUrl = () => {
  return `/api/v1/auth/logout`;
};

export const signOut = (options?: Parameters<typeof generatedEmptyFetch>[1]) => {
  return generatedEmptyFetch<void>(getSignOutUrl(), {
    ...options,
    method: "POST",
  });
};

export const getStartOidcUrl = () => {
  return `/api/v1/auth/oidc`;
};

export const startOidc = async (options?: Parameters<typeof generatedFetch>[1]): Promise<SignInRedirect> => {
  return generatedFetch<SignInRedirect>(getStartOidcUrl(), {
    ...options,
    method: "POST",
  });
};

export const getGetSessionUrl = () => {
  return `/api/v1/auth/session`;
};

export const getSession = async (options?: Parameters<typeof generatedFetch>[1]): Promise<Session> => {
  return generatedFetch<Session>(getGetSessionUrl(), {
    ...options,
    method: "GET",
  });
};

export const getSetupOidcUrl = () => {
  return `/api/v1/auth/setup/oidc`;
};

export const setupOidc = async (
  setupOidcRequest: SetupOidcRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<SignInRedirect> => {
  return generatedFetch<SignInRedirect>(getSetupOidcUrl(), {
    ...options,
    ...jsonRequestOptions("POST", setupOidcRequest, options?.headers),
  });
};

export const getSetupPasswordUrl = () => {
  return `/api/v1/auth/setup/password`;
};

export const setupPassword = (
  setupPasswordRequest: SetupPasswordRequest,
  options?: Parameters<typeof generatedEmptyFetch>[1],
) => {
  return generatedEmptyFetch<void>(getSetupPasswordUrl(), {
    ...options,
    ...jsonRequestOptions("POST", setupPasswordRequest, options?.headers),
  });
};

export const getVerifySetupUrl = () => {
  return `/api/v1/auth/setup/verify`;
};

export const verifySetup = (
  verifySetupRequest: VerifySetupRequest,
  options?: Parameters<typeof generatedEmptyFetch>[1],
) => {
  return generatedEmptyFetch<void>(getVerifySetupUrl(), {
    ...options,
    ...jsonRequestOptions("POST", verifySetupRequest, options?.headers),
  });
};

export const getSetupWithoutAuthenticationUrl = () => {
  return `/api/v1/auth/setup/without-authentication`;
};

export const setupWithoutAuthentication = (
  verifySetupRequest: VerifySetupRequest,
  options?: Parameters<typeof generatedEmptyFetch>[1],
) => {
  return generatedEmptyFetch<void>(getSetupWithoutAuthenticationUrl(), {
    ...options,
    ...jsonRequestOptions("POST", verifySetupRequest, options?.headers),
  });
};

export const getListConnectionsUrl = () => {
  return `/api/v1/connections`;
};

export const listConnections = async (
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionDirectoryEntry[]> => {
  return generatedFetch<ConnectionDirectoryEntry[]>(getListConnectionsUrl(), {
    ...options,
    method: "GET",
  });
};

export const getCreateConnectionUrl = () => {
  return `/api/v1/connections`;
};

export const createConnection = async (
  createConnectionRequest: CreateConnectionRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<Connection> => {
  return generatedFetch<Connection>(getCreateConnectionUrl(), {
    ...options,
    ...jsonRequestOptions("POST", createConnectionRequest, options?.headers),
  });
};

export const getDeleteConnectionUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}`;
};

export const deleteConnection = async (
  connectionId: string,
  deleteConnectionRequest: DeleteConnectionRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionDeletionImpact> => {
  return generatedFetch<ConnectionDeletionImpact>(getDeleteConnectionUrl(connectionId), {
    ...options,
    ...jsonRequestOptions("DELETE", deleteConnectionRequest, options?.headers),
  });
};

export const getRenameConnectionUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}`;
};

export const renameConnection = async (
  connectionId: string,
  renameConnectionRequest: RenameConnectionRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<Connection> => {
  return generatedFetch<Connection>(getRenameConnectionUrl(connectionId), {
    ...options,
    ...jsonRequestOptions("PATCH", renameConnectionRequest, options?.headers),
  });
};

export const getStartAuthenticationUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/authentications`;
};

export const startAuthentication = async (
  connectionId: string,
  startAuthenticationRequest: StartAuthenticationRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<AuthenticationStep> => {
  return generatedFetch<AuthenticationStep>(getStartAuthenticationUrl(connectionId), {
    ...options,
    ...jsonRequestOptions("POST", startAuthenticationRequest, options?.headers),
  });
};

export const getCancelAuthenticationUrl = (connectionId: string, authenticationId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/authentications/${encodeURIComponent(String(authenticationId))}/cancel`;
};

export const cancelAuthentication = async (
  connectionId: string,
  authenticationId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<AuthenticationStep> => {
  return generatedFetch<AuthenticationStep>(getCancelAuthenticationUrl(connectionId, authenticationId), {
    ...options,
    method: "POST",
  });
};

export const getContinueAuthenticationUrl = (connectionId: string, authenticationId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/authentications/${encodeURIComponent(String(authenticationId))}/continue`;
};

export const continueAuthentication = async (
  connectionId: string,
  authenticationId: string,
  continueAuthenticationRequest: ContinueAuthenticationRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<AuthenticationStep> => {
  return generatedFetch<AuthenticationStep>(getContinueAuthenticationUrl(connectionId, authenticationId), {
    ...options,
    ...jsonRequestOptions("POST", continueAuthenticationRequest, options?.headers),
  });
};

export const getGetCallbackEndpointUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/callback-endpoint`;
};

export const getCallbackEndpoint = async (
  connectionId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<CallbackEndpoint> => {
  return generatedFetch<CallbackEndpoint>(getGetCallbackEndpointUrl(connectionId), {
    ...options,
    method: "GET",
  });
};

export const getUpdateConnectionChecksUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/checks`;
};

export const updateConnectionChecks = async (
  connectionId: string,
  connectionChecks: ConnectionChecks,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<Connection> => {
  return generatedFetch<Connection>(getUpdateConnectionChecksUrl(connectionId), {
    ...options,
    ...jsonRequestOptions("PUT", connectionChecks, options?.headers),
  });
};

export const getUpdateConnectionConfigurationUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/configuration`;
};

export const updateConnectionConfiguration = async (
  connectionId: string,
  updateConnectionConfigurationRequest: UpdateConnectionConfigurationRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<Connection> => {
  return generatedFetch<Connection>(getUpdateConnectionConfigurationUrl(connectionId), {
    ...options,
    ...jsonRequestOptions("PUT", updateConnectionConfigurationRequest, options?.headers),
  });
};

export const getGetConnectionDeletionImpactUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/deletion-impact`;
};

export const getConnectionDeletionImpact = async (
  connectionId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionDeletionImpact> => {
  return generatedFetch<ConnectionDeletionImpact>(getGetConnectionDeletionImpactUrl(connectionId), {
    ...options,
    method: "GET",
  });
};

export const getStartDiscoveryUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/discoveries`;
};

export const startDiscovery = async (
  connectionId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionDiscovery> => {
  return generatedFetch<ConnectionDiscovery>(getStartDiscoveryUrl(connectionId), {
    ...options,
    method: "POST",
  });
};

export const getGetLatestDiscoveryUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/discoveries/latest`;
};

export const getLatestDiscovery = async (
  connectionId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionDiscovery | null> => {
  return generatedFetch<ConnectionDiscovery | null>(getGetLatestDiscoveryUrl(connectionId), {
    ...options,
    method: "GET",
  });
};

export const getCancelDiscoveryUrl = (connectionId: string, discoveryId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/discoveries/${encodeURIComponent(String(discoveryId))}/cancel`;
};

export const cancelDiscovery = async (
  connectionId: string,
  discoveryId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionDiscovery> => {
  return generatedFetch<ConnectionDiscovery>(getCancelDiscoveryUrl(connectionId, discoveryId), {
    ...options,
    method: "POST",
  });
};

export const getGetConnectionIconUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/icon`;
};

export const getConnectionIcon = (connectionId: string, options?: Parameters<typeof generatedBinaryFetch>[1]) => {
  return generatedBinaryFetch<ImageBody>(getGetConnectionIconUrl(connectionId), {
    ...options,
    method: "GET",
  });
};

export const getInspectConnectionUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/inspect`;
};

export const inspectConnection = async (
  connectionId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionInspection> => {
  return generatedFetch<ConnectionInspection>(getInspectConnectionUrl(connectionId), {
    ...options,
    method: "GET",
  });
};

export const getListConnectionLibrariesUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/libraries`;
};

export const listConnectionLibraries = async (
  connectionId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionLibrary[]> => {
  return generatedFetch<ConnectionLibrary[]>(getListConnectionLibrariesUrl(connectionId), {
    ...options,
    method: "GET",
  });
};

export const getSelectConnectionLibrariesUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/libraries`;
};

export const selectConnectionLibraries = async (
  connectionId: string,
  selectConnectionLibrariesRequest: SelectConnectionLibrariesRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionLibrary[]> => {
  return generatedFetch<ConnectionLibrary[]>(getSelectConnectionLibrariesUrl(connectionId), {
    ...options,
    ...jsonRequestOptions("PUT", selectConnectionLibrariesRequest, options?.headers),
  });
};

export const getListCheckpointsUrl = (libraryId: string, params?: ListCheckpointsParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0
    ? `/api/v1/libraries/${encodeURIComponent(String(libraryId))}/checkpoints?${stringifiedParams}`
    : `/api/v1/libraries/${encodeURIComponent(String(libraryId))}/checkpoints`;
};

export const listCheckpoints = async (
  libraryId: string,
  params?: ListCheckpointsParams,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<CheckpointPage> => {
  return generatedFetch<CheckpointPage>(getListCheckpointsUrl(libraryId, params), {
    ...options,
    method: "GET",
  });
};

export const getGetLibraryIconUrl = (libraryId: string) => {
  return `/api/v1/libraries/${encodeURIComponent(String(libraryId))}/icon`;
};

export const getLibraryIcon = (libraryId: string, options?: Parameters<typeof generatedBinaryFetch>[1]) => {
  return generatedBinaryFetch<ImageBody>(getGetLibraryIconUrl(libraryId), {
    ...options,
    method: "GET",
  });
};

export const getGetIdentifierSettingsUrl = (libraryId: string) => {
  return `/api/v1/libraries/${encodeURIComponent(String(libraryId))}/identifiers`;
};

export const getIdentifierSettings = async (
  libraryId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<IdentifierSettings> => {
  return generatedFetch<IdentifierSettings>(getGetIdentifierSettingsUrl(libraryId), {
    ...options,
    method: "GET",
  });
};

export const getUpdateIdentifierSettingsUrl = (libraryId: string) => {
  return `/api/v1/libraries/${encodeURIComponent(String(libraryId))}/identifiers`;
};

export const updateIdentifierSettings = async (
  libraryId: string,
  updateIdentifierSettingsRequest: UpdateIdentifierSettingsRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<IdentifierSettings> => {
  return generatedFetch<IdentifierSettings>(getUpdateIdentifierSettingsUrl(libraryId), {
    ...options,
    ...jsonRequestOptions("PUT", updateIdentifierSettingsRequest, options?.headers),
  });
};

export const getListItemsUrl = (libraryId: string, params?: ListItemsParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0
    ? `/api/v1/libraries/${encodeURIComponent(String(libraryId))}/items?${stringifiedParams}`
    : `/api/v1/libraries/${encodeURIComponent(String(libraryId))}/items`;
};

export const listItems = async (
  libraryId: string,
  params?: ListItemsParams,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<CatalogPage> => {
  return generatedFetch<CatalogPage>(getListItemsUrl(libraryId, params), {
    ...options,
    method: "GET",
  });
};

export const getListItemFiltersUrl = (libraryId: string) => {
  return `/api/v1/libraries/${encodeURIComponent(String(libraryId))}/items/filters`;
};

export const listItemFilters = async (
  libraryId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<CatalogFilter[]> => {
  return generatedFetch<CatalogFilter[]>(getListItemFiltersUrl(libraryId), {
    ...options,
    method: "GET",
  });
};

export const getGetItemUrl = (libraryId: string, itemKey: string) => {
  return `/api/v1/libraries/${encodeURIComponent(String(libraryId))}/items/${encodeURIComponent(String(itemKey))}`;
};

export const getItem = async (
  libraryId: string,
  itemKey: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<Item> => {
  return generatedFetch<Item>(getGetItemUrl(libraryId, itemKey), {
    ...options,
    method: "GET",
  });
};

export const getGetItemArtworkUrl = (
  libraryId: string,
  itemKey: string,
  shape: "portrait" | "landscape" | "square",
) => {
  return `/api/v1/libraries/${encodeURIComponent(String(libraryId))}/items/${encodeURIComponent(String(itemKey))}/artwork/${encodeURIComponent(String(shape))}`;
};

export const getItemArtwork = (
  libraryId: string,
  itemKey: string,
  shape: "portrait" | "landscape" | "square",
  options?: Parameters<typeof generatedBinaryFetch>[1],
) => {
  return generatedBinaryFetch<ImageBody>(getGetItemArtworkUrl(libraryId, itemKey, shape), {
    ...options,
    method: "GET",
  });
};

export const getEditItemUrl = (libraryId: string, itemKey: string) => {
  return `/api/v1/libraries/${encodeURIComponent(String(libraryId))}/items/${encodeURIComponent(String(itemKey))}/edits`;
};

export const editItem = async (
  libraryId: string,
  itemKey: string,
  edit: Edit,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<RunDetail> => {
  return generatedFetch<RunDetail>(getEditItemUrl(libraryId, itemKey), {
    ...options,
    ...jsonRequestOptions("POST", edit, options?.headers),
  });
};

export const getListItemEventsUrl = (libraryId: string, itemKey: string, params?: ListItemEventsParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0
    ? `/api/v1/libraries/${encodeURIComponent(String(libraryId))}/items/${encodeURIComponent(String(itemKey))}/events?${stringifiedParams}`
    : `/api/v1/libraries/${encodeURIComponent(String(libraryId))}/items/${encodeURIComponent(String(itemKey))}/events`;
};

export const listItemEvents = async (
  libraryId: string,
  itemKey: string,
  params?: ListItemEventsParams,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<EventPage> => {
  return generatedFetch<EventPage>(getListItemEventsUrl(libraryId, itemKey, params), {
    ...options,
    method: "GET",
  });
};

export const getGetItemIdentifiersUrl = (libraryId: string, itemKey: string) => {
  return `/api/v1/libraries/${encodeURIComponent(String(libraryId))}/items/${encodeURIComponent(String(itemKey))}/identifiers`;
};

export const getItemIdentifiers = async (
  libraryId: string,
  itemKey: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ItemIdentifiers> => {
  return generatedFetch<ItemIdentifiers>(getGetItemIdentifiersUrl(libraryId, itemKey), {
    ...options,
    method: "GET",
  });
};

export const getListItemLocksUrl = (libraryId: string, itemKey: string) => {
  return `/api/v1/libraries/${encodeURIComponent(String(libraryId))}/items/${encodeURIComponent(String(itemKey))}/locks`;
};

export const listItemLocks = async (
  libraryId: string,
  itemKey: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<Lock[]> => {
  return generatedFetch<Lock[]>(getListItemLocksUrl(libraryId, itemKey), {
    ...options,
    method: "GET",
  });
};

export const getLockFieldUrl = (libraryId: string, itemKey: string) => {
  return `/api/v1/libraries/${encodeURIComponent(String(libraryId))}/items/${encodeURIComponent(String(itemKey))}/locks`;
};

export const lockField = async (
  libraryId: string,
  itemKey: string,
  lockFieldRequest: LockFieldRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<Lock> => {
  return generatedFetch<Lock>(getLockFieldUrl(libraryId, itemKey), {
    ...options,
    ...jsonRequestOptions("PUT", lockFieldRequest, options?.headers),
  });
};

export const getUnlockFieldUrl = (libraryId: string, itemKey: string) => {
  return `/api/v1/libraries/${encodeURIComponent(String(libraryId))}/items/${encodeURIComponent(String(itemKey))}/locks`;
};

export const unlockField = (
  libraryId: string,
  itemKey: string,
  field: Field,
  options?: Parameters<typeof generatedEmptyFetch>[1],
) => {
  return generatedEmptyFetch<void>(getUnlockFieldUrl(libraryId, itemKey), {
    ...options,
    ...jsonRequestOptions("DELETE", field, options?.headers),
  });
};

export const getListItemMappingsUrl = (libraryId: string, itemKey: string) => {
  return `/api/v1/libraries/${encodeURIComponent(String(libraryId))}/items/${encodeURIComponent(String(itemKey))}/mappings`;
};

export const listItemMappings = async (
  libraryId: string,
  itemKey: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ItemMapping[]> => {
  return generatedFetch<ItemMapping[]>(getListItemMappingsUrl(libraryId, itemKey), {
    ...options,
    method: "GET",
  });
};

export const getGetProfileUrl = (libraryId: string) => {
  return `/api/v1/libraries/${encodeURIComponent(String(libraryId))}/profile`;
};

export const getProfile = async (
  libraryId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<Profile> => {
  return generatedFetch<Profile>(getGetProfileUrl(libraryId), {
    ...options,
    method: "GET",
  });
};

export const getStartScanUrl = (libraryId: string) => {
  return `/api/v1/libraries/${encodeURIComponent(String(libraryId))}/scans`;
};

export const startScan = async (libraryId: string, options?: Parameters<typeof generatedFetch>[1]): Promise<Scan> => {
  return generatedFetch<Scan>(getStartScanUrl(libraryId), {
    ...options,
    method: "POST",
  });
};

export const getGetLatestScanUrl = (libraryId: string) => {
  return `/api/v1/libraries/${encodeURIComponent(String(libraryId))}/scans/latest`;
};

export const getLatestScan = async (
  libraryId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<Scan | null> => {
  return generatedFetch<Scan | null>(getGetLatestScanUrl(libraryId), {
    ...options,
    method: "GET",
  });
};

export const getListItemVersionsUrl = (libraryId: string, params?: ListItemVersionsParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0
    ? `/api/v1/libraries/${encodeURIComponent(String(libraryId))}/versions?${stringifiedParams}`
    : `/api/v1/libraries/${encodeURIComponent(String(libraryId))}/versions`;
};

export const listItemVersions = async (
  libraryId: string,
  params?: ListItemVersionsParams,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ItemVersionPage> => {
  return generatedFetch<ItemVersionPage>(getListItemVersionsUrl(libraryId, params), {
    ...options,
    method: "GET",
  });
};

export const getListLogsUrl = (params?: ListLogsParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0 ? `/api/v1/logs?${stringifiedParams}` : `/api/v1/logs`;
};

export const listLogs = async (
  params?: ListLogsParams,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<LogPage> => {
  return generatedFetch<LogPage>(getListLogsUrl(params), {
    ...options,
    method: "GET",
  });
};

export const getDownloadLogsUrl = () => {
  return `/api/v1/logs/download`;
};

export const downloadLogs = (options?: Parameters<typeof generatedNdjsonFetch>[1]) => {
  return generatedNdjsonFetch<Response>(getDownloadLogsUrl(), {
    ...options,
    method: "GET",
  });
};

export const getStreamLogsUrl = (params?: StreamLogsParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0 ? `/api/v1/logs/stream?${stringifiedParams}` : `/api/v1/logs/stream`;
};

export const streamLogs = (params?: StreamLogsParams, options?: Parameters<typeof generatedEventStreamFetch>[1]) => {
  return generatedEventStreamFetch<LogEntry>(getStreamLogsUrl(params), {
    ...options,
    method: "GET",
  });
};

export const getListMappingSourcesUrl = () => {
  return `/api/v1/mapping-sources`;
};

export const listMappingSources = async (options?: Parameters<typeof generatedFetch>[1]): Promise<MappingSources> => {
  return generatedFetch<MappingSources>(getListMappingSourcesUrl(), {
    ...options,
    method: "GET",
  });
};

export const getCreateMappingSourceUrl = () => {
  return `/api/v1/mapping-sources`;
};

export const createMappingSource = async (
  saveMappingSourceRequest: SaveMappingSourceRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingState> => {
  return generatedFetch<MappingState>(getCreateMappingSourceUrl(), {
    ...options,
    ...jsonRequestOptions("POST", saveMappingSourceRequest, options?.headers),
  });
};

export const getExportLocalMappingsUrl = () => {
  return `/api/v1/mapping-sources/local/export`;
};

export const exportLocalMappings = (options?: Parameters<typeof generatedTextFetch>[1]) => {
  return generatedTextFetch<string>(getExportLocalMappingsUrl(), {
    ...options,
    method: "GET",
  });
};

export const getOrderMappingSourcesUrl = () => {
  return `/api/v1/mapping-sources/order`;
};

export const orderMappingSources = async (
  orderMappingSourcesRequest: OrderMappingSourcesRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingState> => {
  return generatedFetch<MappingState>(getOrderMappingSourcesUrl(), {
    ...options,
    ...jsonRequestOptions("PUT", orderMappingSourcesRequest, options?.headers),
  });
};

export const getUpdateMappingSourceUrl = (sourceId: string) => {
  return `/api/v1/mapping-sources/${encodeURIComponent(String(sourceId))}`;
};

export const updateMappingSource = async (
  sourceId: string,
  saveMappingSourceRequest: SaveMappingSourceRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingState> => {
  return generatedFetch<MappingState>(getUpdateMappingSourceUrl(sourceId), {
    ...options,
    ...jsonRequestOptions("PUT", saveMappingSourceRequest, options?.headers),
  });
};

export const getDeleteMappingSourceUrl = (sourceId: string) => {
  return `/api/v1/mapping-sources/${encodeURIComponent(String(sourceId))}`;
};

export const deleteMappingSource = async (
  sourceId: string,
  expectedFingerprintRequest: ExpectedFingerprintRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingState> => {
  return generatedFetch<MappingState>(getDeleteMappingSourceUrl(sourceId), {
    ...options,
    ...jsonRequestOptions("DELETE", expectedFingerprintRequest, options?.headers),
  });
};

export const getUpdateMappingSourceEnabledUrl = (sourceId: string) => {
  return `/api/v1/mapping-sources/${encodeURIComponent(String(sourceId))}/enabled`;
};

export const updateMappingSourceEnabled = async (
  sourceId: string,
  updateMappingSourceEnabledRequest: UpdateMappingSourceEnabledRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingState> => {
  return generatedFetch<MappingState>(getUpdateMappingSourceEnabledUrl(sourceId), {
    ...options,
    ...jsonRequestOptions("PUT", updateMappingSourceEnabledRequest, options?.headers),
  });
};

export const getRefreshMappingSourceUrl = (sourceId: string) => {
  return `/api/v1/mapping-sources/${encodeURIComponent(String(sourceId))}/refresh`;
};

export const refreshMappingSource = async (
  sourceId: string,
  expectedFingerprintRequest: ExpectedFingerprintRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingState> => {
  return generatedFetch<MappingState>(getRefreshMappingSourceUrl(sourceId), {
    ...options,
    ...jsonRequestOptions("POST", expectedFingerprintRequest, options?.headers),
  });
};

export const getListMappingsUrl = (params?: ListMappingsParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0 ? `/api/v1/mappings?${stringifiedParams}` : `/api/v1/mappings`;
};

export const listMappings = async (
  params?: ListMappingsParams,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingPage> => {
  return generatedFetch<MappingPage>(getListMappingsUrl(params), {
    ...options,
    method: "GET",
  });
};

export const getSaveMappingUrl = () => {
  return `/api/v1/mappings`;
};

export const saveMapping = async (
  saveMappingRequest: SaveMappingRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingState> => {
  return generatedFetch<MappingState>(getSaveMappingUrl(), {
    ...options,
    ...jsonRequestOptions("POST", saveMappingRequest, options?.headers),
  });
};

export const getCheckMappingUrl = () => {
  return `/api/v1/mappings/check`;
};

export const checkMapping = async (
  checkMappingRequest: CheckMappingRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingCheck> => {
  return generatedFetch<MappingCheck>(getCheckMappingUrl(), {
    ...options,
    ...jsonRequestOptions("POST", checkMappingRequest, options?.headers),
  });
};

export const getListMappingEntriesUrl = (params: ListMappingEntriesParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0 ? `/api/v1/mappings/entries?${stringifiedParams}` : `/api/v1/mappings/entries`;
};

export const listMappingEntries = async (
  params: ListMappingEntriesParams,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingEntry[]> => {
  return generatedFetch<MappingEntry[]>(getListMappingEntriesUrl(params), {
    ...options,
    method: "GET",
  });
};

export const getListMappingPositionsUrl = (params: ListMappingPositionsParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0
    ? `/api/v1/mappings/positions?${stringifiedParams}`
    : `/api/v1/mappings/positions`;
};

export const listMappingPositions = async (
  params: ListMappingPositionsParams,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingPositionPage> => {
  return generatedFetch<MappingPositionPage>(getListMappingPositionsUrl(params), {
    ...options,
    method: "GET",
  });
};

export const getGetMappingStateUrl = () => {
  return `/api/v1/mappings/state`;
};

export const getMappingState = async (options?: Parameters<typeof generatedFetch>[1]): Promise<MappingState> => {
  return generatedFetch<MappingState>(getGetMappingStateUrl(), {
    ...options,
    method: "GET",
  });
};

export const getDeleteMappingUrl = (mappingId: string) => {
  return `/api/v1/mappings/${encodeURIComponent(String(mappingId))}`;
};

export const deleteMapping = async (
  mappingId: string,
  expectedFingerprintRequest: ExpectedFingerprintRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingState> => {
  return generatedFetch<MappingState>(getDeleteMappingUrl(mappingId), {
    ...options,
    ...jsonRequestOptions("DELETE", expectedFingerprintRequest, options?.headers),
  });
};

export const getDecideMappingUrl = (mappingId: string) => {
  return `/api/v1/mappings/${encodeURIComponent(String(mappingId))}/decision`;
};

export const decideMapping = async (
  mappingId: string,
  decideMappingRequest: DecideMappingRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingState> => {
  return generatedFetch<MappingState>(getDecideMappingUrl(mappingId), {
    ...options,
    ...jsonRequestOptions("POST", decideMappingRequest, options?.headers),
  });
};

export const getRevertMappingUrl = (mappingId: string) => {
  return `/api/v1/mappings/${encodeURIComponent(String(mappingId))}/revert`;
};

export const revertMapping = async (
  mappingId: string,
  expectedFingerprintRequest: ExpectedFingerprintRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingState> => {
  return generatedFetch<MappingState>(getRevertMappingUrl(mappingId), {
    ...options,
    ...jsonRequestOptions("POST", expectedFingerprintRequest, options?.headers),
  });
};

export const getListNotificationsUrl = () => {
  return `/api/v1/notifications`;
};

export const listNotifications = async (options?: Parameters<typeof generatedFetch>[1]): Promise<Notification[]> => {
  return generatedFetch<Notification[]>(getListNotificationsUrl(), {
    ...options,
    method: "GET",
  });
};

export const getDismissNotificationsUrl = () => {
  return `/api/v1/notifications/dismiss`;
};

export const dismissNotifications = (options?: Parameters<typeof generatedEmptyFetch>[1]) => {
  return generatedEmptyFetch<void>(getDismissNotificationsUrl(), {
    ...options,
    method: "POST",
  });
};

export const getReadNotificationsUrl = () => {
  return `/api/v1/notifications/read`;
};

export const readNotifications = (
  readNotificationsBody: string[],
  options?: Parameters<typeof generatedEmptyFetch>[1],
) => {
  return generatedEmptyFetch<void>(getReadNotificationsUrl(), {
    ...options,
    ...jsonRequestOptions("POST", readNotificationsBody, options?.headers),
  });
};

export const getUpdateNotificationUrl = (notificationId: string) => {
  return `/api/v1/notifications/${encodeURIComponent(String(notificationId))}`;
};

export const updateNotification = (
  notificationId: string,
  notificationAction: NotificationAction,
  options?: Parameters<typeof generatedEmptyFetch>[1],
) => {
  return generatedEmptyFetch<void>(getUpdateNotificationUrl(notificationId), {
    ...options,
    ...jsonRequestOptions("POST", notificationAction, options?.headers),
  });
};

export const getGetOpenapiUrl = () => {
  return `/api/v1/openapi.json`;
};

export const getOpenapi = async (options?: Parameters<typeof generatedFetch>[1]): Promise<OpenApiDocumentResponse> => {
  return generatedFetch<OpenApiDocumentResponse>(getGetOpenapiUrl(), {
    ...options,
    method: "GET",
  });
};

export const getGetOperationsUrl = () => {
  return `/api/v1/operations`;
};

export const getOperations = async (options?: Parameters<typeof generatedFetch>[1]): Promise<Operations> => {
  return generatedFetch<Operations>(getGetOperationsUrl(), {
    ...options,
    method: "GET",
  });
};

export const getListProviderSourcesUrl = () => {
  return `/api/v1/provider-sources`;
};

export const listProviderSources = async (
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ProviderSource[]> => {
  return generatedFetch<ProviderSource[]>(getListProviderSourcesUrl(), {
    ...options,
    method: "GET",
  });
};

export const getCreateProviderSourceUrl = () => {
  return `/api/v1/provider-sources`;
};

export const createProviderSource = async (
  createProviderSourceRequest: CreateProviderSourceRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ProviderSource> => {
  return generatedFetch<ProviderSource>(getCreateProviderSourceUrl(), {
    ...options,
    ...jsonRequestOptions("POST", createProviderSourceRequest, options?.headers),
  });
};

export const getDeleteProviderSourceUrl = (sourceId: string) => {
  return `/api/v1/provider-sources/${encodeURIComponent(String(sourceId))}`;
};

export const deleteProviderSource = (sourceId: string, options?: Parameters<typeof generatedEmptyFetch>[1]) => {
  return generatedEmptyFetch<void>(getDeleteProviderSourceUrl(sourceId), {
    ...options,
    method: "DELETE",
  });
};

export const getUpdateProviderSourceChecksUrl = (sourceId: string) => {
  return `/api/v1/provider-sources/${encodeURIComponent(String(sourceId))}/checks`;
};

export const updateProviderSourceChecks = async (
  sourceId: string,
  providerSourceChecks: ProviderSourceChecks,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ProviderSource> => {
  return generatedFetch<ProviderSource>(getUpdateProviderSourceChecksUrl(sourceId), {
    ...options,
    ...jsonRequestOptions("PUT", providerSourceChecks, options?.headers),
  });
};

export const getInspectProviderReleaseUrl = (sourceId: string, providerId: string, version: string) => {
  return `/api/v1/provider-sources/${encodeURIComponent(String(sourceId))}/providers/${encodeURIComponent(String(providerId))}/releases/${encodeURIComponent(String(version))}`;
};

export const inspectProviderRelease = async (
  sourceId: string,
  providerId: string,
  version: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ProviderReleaseInspection> => {
  return generatedFetch<ProviderReleaseInspection>(getInspectProviderReleaseUrl(sourceId, providerId, version), {
    ...options,
    method: "GET",
  });
};

export const getRefreshProviderSourceUrl = (sourceId: string) => {
  return `/api/v1/provider-sources/${encodeURIComponent(String(sourceId))}/refresh`;
};

export const refreshProviderSource = async (
  sourceId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ProviderSource> => {
  return generatedFetch<ProviderSource>(getRefreshProviderSourceUrl(sourceId), {
    ...options,
    method: "POST",
  });
};

export const getUpdateProviderSourceTrustUrl = (sourceId: string) => {
  return `/api/v1/provider-sources/${encodeURIComponent(String(sourceId))}/trust`;
};

export const updateProviderSourceTrust = async (
  sourceId: string,
  updateProviderSourceTrustRequest: UpdateProviderSourceTrustRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ProviderSource> => {
  return generatedFetch<ProviderSource>(getUpdateProviderSourceTrustUrl(sourceId), {
    ...options,
    ...jsonRequestOptions("PUT", updateProviderSourceTrustRequest, options?.headers),
  });
};

export const getListProvidersUrl = () => {
  return `/api/v1/providers`;
};

export const listProviders = async (options?: Parameters<typeof generatedFetch>[1]): Promise<Provider[]> => {
  return generatedFetch<Provider[]>(getListProvidersUrl(), {
    ...options,
    method: "GET",
  });
};

export const getInstallProviderUrl = () => {
  return `/api/v1/providers`;
};

export const installProvider = async (
  installProviderRequest: InstallProviderRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<Provider> => {
  return generatedFetch<Provider>(getInstallProviderUrl(), {
    ...options,
    ...jsonRequestOptions("POST", installProviderRequest, options?.headers),
  });
};

export const getDeleteProviderUrl = (providerId: string) => {
  return `/api/v1/providers/${encodeURIComponent(String(providerId))}`;
};

export const deleteProvider = (providerId: string, options?: Parameters<typeof generatedEmptyFetch>[1]) => {
  return generatedEmptyFetch<void>(getDeleteProviderUrl(providerId), {
    ...options,
    method: "DELETE",
  });
};

export const getGetProviderIconUrl = (providerId: string) => {
  return `/api/v1/providers/${encodeURIComponent(String(providerId))}/icon`;
};

export const getProviderIcon = (providerId: string, options?: Parameters<typeof generatedBinaryFetch>[1]) => {
  return generatedBinaryFetch<ImageBody>(getGetProviderIconUrl(providerId), {
    ...options,
    method: "GET",
  });
};

export const getListProviderInstallationsUrl = (providerId: string) => {
  return `/api/v1/providers/${encodeURIComponent(String(providerId))}/installations`;
};

export const listProviderInstallations = async (
  providerId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ProviderInstallation[]> => {
  return generatedFetch<ProviderInstallation[]>(getListProviderInstallationsUrl(providerId), {
    ...options,
    method: "GET",
  });
};

export const getUpdateProviderReleaseUrl = (providerId: string) => {
  return `/api/v1/providers/${encodeURIComponent(String(providerId))}/release`;
};

export const updateProviderRelease = async (
  providerId: string,
  updateProviderReleaseRequest: UpdateProviderReleaseRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<Provider> => {
  return generatedFetch<Provider>(getUpdateProviderReleaseUrl(providerId), {
    ...options,
    ...jsonRequestOptions("PUT", updateProviderReleaseRequest, options?.headers),
  });
};

export const getUpdateProviderPolicyUrl = (providerId: string) => {
  return `/api/v1/providers/${encodeURIComponent(String(providerId))}/update-policy`;
};

export const updateProviderPolicy = async (
  providerId: string,
  updateProviderPolicyRequest: UpdateProviderPolicyRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<Provider> => {
  return generatedFetch<Provider>(getUpdateProviderPolicyUrl(providerId), {
    ...options,
    ...jsonRequestOptions("PUT", updateProviderPolicyRequest, options?.headers),
  });
};

export const getGetInstanceSettingsUrl = () => {
  return `/api/v1/settings/instance`;
};

export const getInstanceSettings = async (
  options?: Parameters<typeof generatedFetch>[1],
): Promise<InstanceSettings> => {
  return generatedFetch<InstanceSettings>(getGetInstanceSettingsUrl(), {
    ...options,
    method: "GET",
  });
};

export const getUpdateInstanceSettingsUrl = () => {
  return `/api/v1/settings/instance`;
};

export const updateInstanceSettings = async (
  updateInstanceSettingsBody: UpdateInstanceSettings,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<InstanceSettings> => {
  return generatedFetch<InstanceSettings>(getUpdateInstanceSettingsUrl(), {
    ...options,
    ...jsonRequestOptions("PUT", updateInstanceSettingsBody, options?.headers),
  });
};

export const getGetSignInSettingsUrl = () => {
  return `/api/v1/settings/sign-in`;
};

export const getSignInSettings = async (options?: Parameters<typeof generatedFetch>[1]): Promise<SignInSettings> => {
  return generatedFetch<SignInSettings>(getGetSignInSettingsUrl(), {
    ...options,
    method: "GET",
  });
};

export const getConnectOidcUrl = () => {
  return `/api/v1/settings/sign-in/oidc`;
};

export const connectOidc = async (
  oidcClient: OidcClient,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<SignInRedirect> => {
  return generatedFetch<SignInRedirect>(getConnectOidcUrl(), {
    ...options,
    ...jsonRequestOptions("POST", oidcClient, options?.headers),
  });
};

export const getDisconnectOidcUrl = () => {
  return `/api/v1/settings/sign-in/oidc`;
};

export const disconnectOidc = (options?: Parameters<typeof generatedEmptyFetch>[1]) => {
  return generatedEmptyFetch<void>(getDisconnectOidcUrl(), {
    ...options,
    method: "DELETE",
  });
};

export const getUpdatePasswordUrl = () => {
  return `/api/v1/settings/sign-in/password`;
};

export const updatePassword = (changePassword: ChangePassword, options?: Parameters<typeof generatedEmptyFetch>[1]) => {
  return generatedEmptyFetch<void>(getUpdatePasswordUrl(), {
    ...options,
    ...jsonRequestOptions("PUT", changePassword, options?.headers),
  });
};

export const getAddPasswordUrl = () => {
  return `/api/v1/settings/sign-in/password`;
};

export const addPassword = (credentials: Credentials, options?: Parameters<typeof generatedEmptyFetch>[1]) => {
  return generatedEmptyFetch<void>(getAddPasswordUrl(), {
    ...options,
    ...jsonRequestOptions("POST", credentials, options?.headers),
  });
};

export const getListFindingsUrl = (params?: ListFindingsParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0 ? `/api/v1/sync/findings?${stringifiedParams}` : `/api/v1/sync/findings`;
};

export const listFindings = async (
  params?: ListFindingsParams,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<FindingPage> => {
  return generatedFetch<FindingPage>(getListFindingsUrl(params), {
    ...options,
    method: "GET",
  });
};

export const getListFindingItemsUrl = (findingId: string, params?: ListFindingItemsParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0
    ? `/api/v1/sync/findings/${encodeURIComponent(String(findingId))}/items?${stringifiedParams}`
    : `/api/v1/sync/findings/${encodeURIComponent(String(findingId))}/items`;
};

export const listFindingItems = async (
  findingId: string,
  params?: ListFindingItemsParams,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<FindingItemPage> => {
  return generatedFetch<FindingItemPage>(getListFindingItemsUrl(findingId, params), {
    ...options,
    method: "GET",
  });
};

export const getListPoliciesUrl = () => {
  return `/api/v1/sync/policies`;
};

export const listPolicies = async (options?: Parameters<typeof generatedFetch>[1]): Promise<Policy[]> => {
  return generatedFetch<Policy[]>(getListPoliciesUrl(), {
    ...options,
    method: "GET",
  });
};

export const getCreatePolicyUrl = () => {
  return `/api/v1/sync/policies`;
};

export const createPolicy = async (
  policyDraft: PolicyDraft,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<Policy> => {
  return generatedFetch<Policy>(getCreatePolicyUrl(), {
    ...options,
    ...jsonRequestOptions("POST", policyDraft, options?.headers),
  });
};

export const getUpdatePolicyUrl = (policyId: string) => {
  return `/api/v1/sync/policies/${encodeURIComponent(String(policyId))}`;
};

export const updatePolicy = async (
  policyId: string,
  updatePolicyRequest: UpdatePolicyRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<Policy> => {
  return generatedFetch<Policy>(getUpdatePolicyUrl(policyId), {
    ...options,
    ...jsonRequestOptions("PUT", updatePolicyRequest, options?.headers),
  });
};

export const getDeletePolicyUrl = (policyId: string) => {
  return `/api/v1/sync/policies/${encodeURIComponent(String(policyId))}`;
};

export const deletePolicy = (policyId: string, options?: Parameters<typeof generatedEmptyFetch>[1]) => {
  return generatedEmptyFetch<void>(getDeletePolicyUrl(policyId), {
    ...options,
    method: "DELETE",
  });
};

export const getStartRunUrl = (policyId: string) => {
  return `/api/v1/sync/policies/${encodeURIComponent(String(policyId))}/runs`;
};

export const startRun = async (
  policyId: string,
  startRunRequest: StartRunRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<RunDetail> => {
  return generatedFetch<RunDetail>(getStartRunUrl(policyId), {
    ...options,
    ...jsonRequestOptions("POST", startRunRequest, options?.headers),
  });
};

export const getPreviewSyncUrl = () => {
  return `/api/v1/sync/preview`;
};

export const previewSync = async (route: Route, options?: Parameters<typeof generatedFetch>[1]): Promise<Plan> => {
  return generatedFetch<Plan>(getPreviewSyncUrl(), {
    ...options,
    ...jsonRequestOptions("POST", route, options?.headers),
  });
};

export const getStartRecoveryUrl = () => {
  return `/api/v1/sync/recoveries`;
};

export const startRecovery = async (
  recoveryRequest: RecoveryRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<RunDetail> => {
  return generatedFetch<RunDetail>(getStartRecoveryUrl(), {
    ...options,
    ...jsonRequestOptions("POST", recoveryRequest, options?.headers),
  });
};

export const getListRunsUrl = (params?: ListRunsParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0 ? `/api/v1/sync/runs?${stringifiedParams}` : `/api/v1/sync/runs`;
};

export const listRuns = async (
  params?: ListRunsParams,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<RunPage> => {
  return generatedFetch<RunPage>(getListRunsUrl(params), {
    ...options,
    method: "GET",
  });
};

export const getGetRunUrl = (runId: string) => {
  return `/api/v1/sync/runs/${encodeURIComponent(String(runId))}`;
};

export const getRun = async (runId: string, options?: Parameters<typeof generatedFetch>[1]): Promise<RunDetail> => {
  return generatedFetch<RunDetail>(getGetRunUrl(runId), {
    ...options,
    method: "GET",
  });
};

export const getCancelRunUrl = (runId: string) => {
  return `/api/v1/sync/runs/${encodeURIComponent(String(runId))}/cancel`;
};

export const cancelRun = (runId: string, options?: Parameters<typeof generatedEmptyFetch>[1]) => {
  return generatedEmptyFetch<void>(getCancelRunUrl(runId), {
    ...options,
    method: "POST",
  });
};

export const getResolveWriteUrl = (runId: string) => {
  return `/api/v1/sync/runs/${encodeURIComponent(String(runId))}/resolve`;
};

export const resolveWrite = async (
  runId: string,
  resolveWriteRequest: ResolveWriteRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<RunDetail> => {
  return generatedFetch<RunDetail>(getResolveWriteUrl(runId), {
    ...options,
    ...jsonRequestOptions("POST", resolveWriteRequest, options?.headers),
  });
};

export const getReviewRunUrl = (runId: string) => {
  return `/api/v1/sync/runs/${encodeURIComponent(String(runId))}/review`;
};

export const reviewRun = async (
  runId: string,
  reviewRunRequest: ReviewRunRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<RunDetail> => {
  return generatedFetch<RunDetail>(getReviewRunUrl(runId), {
    ...options,
    ...jsonRequestOptions("POST", reviewRunRequest, options?.headers),
  });
};

export const getListRunWritesUrl = (runId: string, params?: ListRunWritesParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0
    ? `/api/v1/sync/runs/${encodeURIComponent(String(runId))}/writes?${stringifiedParams}`
    : `/api/v1/sync/runs/${encodeURIComponent(String(runId))}/writes`;
};

export const listRunWrites = async (
  runId: string,
  params?: ListRunWritesParams,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<WritePage> => {
  return generatedFetch<WritePage>(getListRunWritesUrl(runId, params), {
    ...options,
    method: "GET",
  });
};

export const getListUsersUrl = () => {
  return `/api/v1/users`;
};

export const listUsers = async (options?: Parameters<typeof generatedFetch>[1]): Promise<Account[]> => {
  return generatedFetch<Account[]>(getListUsersUrl(), {
    ...options,
    method: "GET",
  });
};

export const getCreateUserUrl = () => {
  return `/api/v1/users`;
};

export const createUser = (credentials: Credentials, options?: Parameters<typeof generatedEmptyFetch>[1]) => {
  return generatedEmptyFetch<void>(getCreateUserUrl(), {
    ...options,
    ...jsonRequestOptions("POST", credentials, options?.headers),
  });
};

export const getDeleteUserUrl = (userId: string) => {
  return `/api/v1/users/${encodeURIComponent(String(userId))}`;
};

export const deleteUser = (userId: string, options?: Parameters<typeof generatedEmptyFetch>[1]) => {
  return generatedEmptyFetch<void>(getDeleteUserUrl(userId), {
    ...options,
    method: "DELETE",
  });
};

export const getUpdateUserAccessUrl = (userId: string) => {
  return `/api/v1/users/${encodeURIComponent(String(userId))}/access`;
};

export const updateUserAccess = (
  userId: string,
  accountAccess: AccountAccess,
  options?: Parameters<typeof generatedEmptyFetch>[1],
) => {
  return generatedEmptyFetch<void>(getUpdateUserAccessUrl(userId), {
    ...options,
    ...jsonRequestOptions("PUT", accountAccess, options?.headers),
  });
};

export const getResetPasswordUrl = (userId: string) => {
  return `/api/v1/users/${encodeURIComponent(String(userId))}/password`;
};

export const resetPassword = (
  userId: string,
  resetPasswordBody: ResetPassword,
  options?: Parameters<typeof generatedEmptyFetch>[1],
) => {
  return generatedEmptyFetch<void>(getResetPasswordUrl(userId), {
    ...options,
    ...jsonRequestOptions("PUT", resetPasswordBody, options?.headers),
  });
};

export const getRevokeSessionsUrl = (userId: string) => {
  return `/api/v1/users/${encodeURIComponent(String(userId))}/sessions`;
};

export const revokeSessions = (userId: string, options?: Parameters<typeof generatedEmptyFetch>[1]) => {
  return generatedEmptyFetch<void>(getRevokeSessionsUrl(userId), {
    ...options,
    method: "DELETE",
  });
};
