import { generatedFetch } from "$/lib/api/client";
import { generatedEmptyFetch } from "$/lib/api/client";
import { generatedNdjsonFetch } from "$/lib/api/client";
import { generatedEventStreamFetch } from "$/lib/api/client";
import { generatedTextFetch } from "$/lib/api/client";
import { generatedBinaryFetch } from "$/lib/api/client";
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

export interface Artwork {
  key: string;
  kind: string;
  namespace: string;
}

export interface Key {
  namespace: string;
  value: string;
}

export interface Activity {
  artwork: Artwork[];
  artworkItemKey?: string | null;
  connectionIcon?: Key | null;
  connectionId?: string | null;
  connectionName?: string | null;
  id: string;
  itemKey?: string | null;
  kind: string;
  occurredAt: number;
  runId?: string | null;
  sourceId?: string | null;
  sourceName?: string | null;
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
  minimum_exclusive: boolean;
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

export type Selection = (typeof Selection)[keyof typeof Selection];

export const Selection = {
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
  effects: Selection[];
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
  sourceId?: string | null;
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

export type RunTrigger = (typeof RunTrigger)[keyof typeof RunTrigger];

export const RunTrigger = {
  manual: "manual",
  schedule: "schedule",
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

export type Signed64 = string;

export type HexBytes = string;

export type ScalarValueDto =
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
      kind: "timestampMilliseconds";
      value: Signed64;
    };

export interface AdapterConfigurationOptionResponse {
  displayName: string;
  value: ScalarValueDto;
}

export type AdapterValueKindResponse = (typeof AdapterValueKindResponse)[keyof typeof AdapterValueKindResponse];

export const AdapterValueKindResponse = {
  text: "text",
  integer: "integer",
  decimal: "decimal",
  boolean: "boolean",
  timestamp: "timestamp",
  bytes: "bytes",
} as const;

export interface AdapterConfigurationFieldResponse {
  defaultValue?: ScalarValueDto | null;
  displayName: string;
  key: string;
  options: AdapterConfigurationOptionResponse[];
  optionsOnly: boolean;
  placeholder: string;
  required: boolean;
  secret: boolean;
  valueKind: AdapterValueKindResponse;
}

export interface AdapterSecretPatchRequest {
  key: string;
  value?: HexBytes | null;
}

export interface AdapterSecretRequest {
  key: string;
  value: HexBytes;
}

export interface AdapterSettingRequest {
  key: string;
  value: ScalarValueDto;
}

export interface AdapterSettingResponse {
  key: string;
  value: ScalarValueDto;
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

export interface AuthenticationAccountResponse {
  displayName: string;
  key: Key;
}

export interface TermResponse {
  name: string;
  namespace: string;
}

export interface AuthenticationMethodResponse {
  displayName: string;
  fields: AdapterConfigurationFieldResponse[];
  interactions: TermResponse[];
  key: string;
}

export interface AuthenticationPromptResponse {
  fields: AdapterConfigurationFieldResponse[];
  message: string;
  userCode: string;
  verificationUrl: string;
}

export type AuthenticationStatusResponse =
  (typeof AuthenticationStatusResponse)[keyof typeof AuthenticationStatusResponse];

export const AuthenticationStatusResponse = {
  waiting: "waiting",
  inputRequired: "inputRequired",
  completed: "completed",
  cancelled: "cancelled",
  expired: "expired",
  unsupported: "unsupported",
} as const;

export interface RetryAfterResponse {
  nanoseconds: number;
  seconds: Signed64;
}

export interface AuthenticationStepResponse {
  accounts: AuthenticationAccountResponse[];
  id: string;
  prompt?: AuthenticationPromptResponse | null;
  retryAfter?: RetryAfterResponse | null;
  status: AuthenticationStatusResponse;
}

export interface AvailableProviderSnapshot {
  providerId: string;
  versions: string[];
}

export interface BackupRun {
  actor: string;
  destination: string;
  encrypted: boolean;
  error?: string | null;
  finishedAt?: number | null;
  id: string;
  removed: boolean;
  sizeBytes?: number | null;
  startedAt: number;
}

export type BinaryAssetBody = Blob;

export interface BinaryAssetReferenceResponse {
  href: string;
  key: Key;
  kind: TermResponse;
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

export interface FilterOperator {
  arity: FilterArity;
  hint?: string | null;
  label: string;
  name: string;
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
  selector?: string | null;
  valueType: FilterType;
}

export interface ChangePassword {
  currentPassword: string;
  password: string;
}

export interface ChangeProviderSourceTrustRequest {
  trusted: boolean;
}

export type ProviderUpdatePolicy = (typeof ProviderUpdatePolicy)[keyof typeof ProviderUpdatePolicy];

export const ProviderUpdatePolicy = {
  manual: "manual",
  automatic: "automatic",
  pinned: "pinned",
} as const;

export interface ChangeProviderUpdatePolicyRequest {
  updatePolicy: ProviderUpdatePolicy;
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

export interface ConnectionDeletionImpactResponse {
  activeDiscoveryCount: Signed64;
  authenticationSessionCount: Signed64;
  connectionId: string;
  discoveryCount: Signed64;
  sourceCount: Signed64;
}

export type ConnectionStatusResponse = (typeof ConnectionStatusResponse)[keyof typeof ConnectionStatusResponse];

export const ConnectionStatusResponse = {
  pending: "pending",
  ready: "ready",
  unavailable: "unavailable",
  disabled: "disabled",
} as const;

export interface ConnectionResponse {
  createdAt: string;
  displayName: string;
  id: string;
  providerId: string;
  status: ConnectionStatusResponse;
  updatedAt: string;
}

export type SourceAvailabilityResponse = (typeof SourceAvailabilityResponse)[keyof typeof SourceAvailabilityResponse];

export const SourceAvailabilityResponse = {
  available: "available",
  unavailable: "unavailable",
  removed: "removed",
} as const;

export interface ConnectionSourceResponse {
  accountDisplayName: string;
  accountId: string;
  artwork: BinaryAssetReferenceResponse[];
  availability: SourceAvailabilityResponse;
  capabilityRevision: Signed64;
  connectionArtwork: BinaryAssetReferenceResponse[];
  displayName: string;
  id: string;
  included: boolean;
  kind: TermResponse;
}

export type ConnectionDirectoryResponse = ConnectionResponse & {
  providerName?: string | null;
  sources: ConnectionSourceResponse[];
};

export interface ConnectionDiscovery {
  cancelRequested: boolean;
  connectionId: string;
  createdAt: number;
  error?: string | null;
  finishedAt?: number | null;
  id: string;
  startedAt?: number | null;
  status: string;
  terminal: boolean;
}

export interface FieldProblemResponse {
  code: string;
  message: string;
  path: string;
}

export interface ConnectionInspectionResponse {
  authenticationMethods: AuthenticationMethodResponse[];
  configuredSecretKeys: string[];
  fieldProblems: FieldProblemResponse[];
  fields: AdapterConfigurationFieldResponse[];
  settings: AdapterSettingResponse[];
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

export interface ContinueAuthenticationRequest {
  values: AdapterSettingRequest[];
}

export interface CreateConnectionRequest {
  displayName: string;
  providerId: string;
  secrets: AdapterSecretRequest[];
  settings: AdapterSettingRequest[];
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
  confirmed: boolean;
  forget?: boolean;
}

export interface Edit {
  fields: FieldValue[];
  lock?: LockMode | null;
}

export interface EffectReceipt {
  channel: Selection;
  confirmed: boolean;
  event?: string | null;
  field?: Field | null;
}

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
  artwork: Artwork[];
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

export interface Entry {
  ancestors: Ancestor[];
  hasChildren: boolean;
  item: Item;
}

export interface RetryAdviceResponse {
  after?: RetryAfterResponse | null;
  retryable: boolean;
}

export interface ErrorResponse {
  code: string;
  fieldProblems: FieldProblemResponse[];
  message: string;
  providerCode?: string | null;
  retry?: RetryAdviceResponse | null;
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
  policyId?: string | null;
  runId: string;
  runName: string;
  sourceId?: string | null;
}

export interface FindingItem {
  detail?: string | null;
  itemKey?: string | null;
  position: number;
  reference?: string | null;
  title?: string | null;
}

export interface FindingItemsPage {
  items: FindingItem[];
  nextCursor?: number | null;
}

export interface FindingsPage {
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
  backupsAvailable: boolean;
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
  claimIds: string[];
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

export interface LibraryOperations {
  historyError?: string | null;
  historyPending: boolean;
  historyThrough?: number | null;
  lastCompleteAt?: number | null;
  name: string;
  nextRetryAt?: number | null;
  oldestQueuedAt?: number | null;
  oldestUncertainAt?: number | null;
  providerGeneration?: number | null;
  quarantined: boolean;
  rateLimitedUntil?: number | null;
  restorePending: boolean;
  sourceId: string;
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

export type OpaqueJson = string;

export type LogEntryResponseFields = { [key: string]: OpaqueJson };

export type LogEntryResponseSpan = { [key: string]: OpaqueJson } | null;

export type LogEntryResponseSpansItem = { [key: string]: OpaqueJson };

export interface LogEntryResponse {
  cursor: string;
  fields: LogEntryResponseFields;
  level: string;
  span?: LogEntryResponseSpan;
  spans?: LogEntryResponseSpansItem[];
  target: string;
  timestamp: string;
}

export interface LogPageResponse {
  entries: LogEntryResponse[];
  hasMoreAfter: boolean;
  hasMoreBefore: boolean;
}

export interface LoginRedirect {
  url: string;
}

export interface MappingCatalogItem {
  artwork: Artwork[];
  connectionId: string;
  connectionName: string;
  direct: boolean;
  itemKey: string;
  reference: string;
  sourceId: string;
  sourceName: string;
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
  detail: string;
  identifiers: MappingIdentifier[];
  image: string | null;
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
  claimId: string;
  inCatalog: boolean;
  left: string;
  metadata: string[];
  operator: string;
  rejected: boolean;
  right: string;
  selectedSource?: string | null;
  sources: string[];
}

export interface MappingPage {
  fingerprint: string;
  items: MappingResult[];
  nextCursor?: string | null;
}

export type MappingPositionContext = { [key: string]: string };

export type MappingPositionCoordinates = { [key: string]: string };

export interface MappingPosition {
  context: MappingPositionContext;
  coordinates: MappingPositionCoordinates;
  detail: string;
  label: string;
}

export interface MappingPositions {
  complete: boolean;
  next: string | null;
  rows: MappingPosition[];
}

export type MappingSourceKind = (typeof MappingSourceKind)[keyof typeof MappingSourceKind];

export const MappingSourceKind = {
  local: "local",
  git: "git",
} as const;

export type Unsigned64 = string;

export interface MappingSourceResponse {
  branch?: string | null;
  cachedRecords: Unsigned64;
  checkStartedAt?: string | null;
  consecutiveFailures: number;
  displayName: string;
  enabled: boolean;
  id: string;
  intervalMinutes?: number | null;
  kind: MappingSourceKind;
  lastCheckedAt?: string | null;
  lastError?: string | null;
  lastSuccessfulCheckAt?: string | null;
  lastUpdatedAt?: string | null;
  nextCheckAt?: string | null;
  priority: number;
  revision?: string | null;
  url?: string | null;
}

export interface MappingSourcesResponse {
  fingerprint: string;
  sources: MappingSourceResponse[];
}

export interface MappingStateResponse {
  active: Unsigned64;
  fingerprint: string;
  records: Unsigned64;
  rejected: Unsigned64;
}

export interface MembershipRoute {
  destination: string;
  destinationList: string;
  mirror?: boolean;
  source: string;
  sourceList: string;
}

export type NoticeAction = (typeof NoticeAction)[keyof typeof NoticeAction];

export const NoticeAction = {
  read: "read",
  dismiss: "dismiss",
} as const;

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

export interface OrderMappingSources {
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
  backupsAvailable: boolean;
  databaseBytes?: number | null;
  embedded: boolean;
  lastBackup?: number | null;
  latestRelease?: Release | null;
  nextBackup?: number | null;
  pendingRestart: boolean;
  releaseCheckFailed: boolean;
  releaseCheckedAt?: number | null;
  runningWorkers: number;
  totalBytes?: number | null;
  uptimeSeconds: number;
  version: string;
  workers: number;
}

export interface Page {
  entries: Entry[];
  nextCursor?: string | null;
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

export type Resolver = (typeof Resolver)[keyof typeof Resolver];

export const Resolver = {
  union: "union",
  precedence: "precedence",
  latest: "latest",
  maximum: "maximum",
  unanimous: "unanimous",
  merge: "merge",
} as const;

export interface Selected {
  data: Selection;
  resolver: Resolver;
}

export interface PreviewRequest {
  destinations: string[];
  memberships?: MembershipRoute[];
  progressCounting?: ProgressCounting;
  rules?: Rules;
  selections?: Selected[];
  sources: string[];
}

export type Schedule =
  | {
      kind: "manual";
    }
  | {
      expression: string;
      kind: "cron";
    };

export interface PolicyDraft {
  enabled: boolean;
  name: string;
  request: PreviewRequest;
  review: boolean;
  schedule: Schedule;
}

export interface Policy {
  draft: PolicyDraft;
  id: string;
  nextRunAt?: number | null;
  revision: number;
}

export interface Preview {
  findings: FindingSummary[];
  writes: ProposedWrite[];
}

export interface WriteEffect {
  affects: Selection[];
  description: string;
}

export interface Profile {
  callbacks: boolean;
  capabilityProfiles: CapabilityProfile[];
  identityNamespaces?: string[];
  listEvents: boolean;
  lookupNamespaces: string[];
  maximumWrites: number;
  mutation?: MutationContract | null;
  watch: boolean;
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

export interface ProviderActivationResponse {
  artifactId: string;
  generation: Signed64;
  previousArtifactId?: string | null;
  reason?: string | null;
  selectionKind: string;
}

export interface RetainedProviderInstallationSnapshot {
  active: boolean;
  artifactId: string;
  binaryDigest: string;
  compatible: boolean;
  indexDigest: string;
  platform?: string | null;
  verified: boolean;
  version: string;
}

export interface ProviderHistoryResponse {
  activations: ProviderActivationResponse[];
  artifactId: string;
  generation: Signed64;
  installations: RetainedProviderInstallationSnapshot[];
  providerId: string;
}

export interface ProviderMaintainerSnapshot {
  email?: string | null;
  name: string;
  url?: string | null;
}

export type ProviderPublisher =
  | {
      identities: string[];
      issuer: string;
      method: "keyless";
    }
  | {
      method: "publicKey";
      pem: string;
    };

export type ProviderReleaseCompatibility =
  (typeof ProviderReleaseCompatibility)[keyof typeof ProviderReleaseCompatibility];

export const ProviderReleaseCompatibility = {
  compatible: "compatible",
  unsupportedPlatform: "unsupportedPlatform",
  incompatibleProtocol: "incompatibleProtocol",
} as const;

export interface ProviderReleaseInspectionResponse {
  binaryDigest?: string | null;
  binarySize?: number | null;
  compatibility: ProviderReleaseCompatibility;
  description?: string | null;
  distributor?: string | null;
  documentationUrl?: string | null;
  homepageUrl?: string | null;
  indexDigest: string;
  license?: string | null;
  maintainer?: ProviderMaintainerSnapshot | null;
  manifestDigest?: string | null;
  metadataDigest?: string | null;
  name?: string | null;
  platform: string;
  platforms: string[];
  protocol: string;
  providerId: string;
  publishedAt?: string | null;
  publisher?: string | null;
  releaseNotesUrl?: string | null;
  repositoryUrl?: string | null;
  revision?: string | null;
  verificationError?: string | null;
  version: string;
}

export interface ProviderUpdateResponse {
  discoveredAt: string;
  version: string;
}

export interface ProviderResponse {
  availableUpdate?: ProviderUpdateResponse | null;
  binaryDigest: string;
  description?: string | null;
  indexDigest: string;
  installedAt: string;
  lastUpdateError?: string | null;
  name?: string | null;
  platform: string;
  providerId: string;
  publisher?: string | null;
  sourceId: string;
  updatePolicy: ProviderUpdatePolicy;
  updatedAt: string;
  version: string;
}

export interface ProviderSourceChecks {
  enabled: boolean;
  intervalMinutes: number;
}

export interface ProviderSourceResponse {
  availableProviders: AvailableProviderSnapshot[];
  checks: ProviderSourceChecks;
  id: string;
  lastCheckedAt?: string | null;
  lastError?: string | null;
  publisher?: ProviderPublisher | null;
  repositoryUrl: string;
  revokedAt?: string | null;
  trustedAt: string;
}

export interface ReconfigureConnectionRequest {
  secretPatches: AdapterSecretPatchRequest[];
  settings: AdapterSettingRequest[];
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
      revision: number;
      source: string;
    }
  | {
      checkpoint: string;
      kind: "library";
      source: string;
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

export interface ResolveAttempt {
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

export interface Review {
  decision: ReviewDecision;
  reviewToken: string;
  writes?: string[] | null;
}

export interface ReviewImpact {
  clearances: number;
  completionChanges: number;
  entries: number;
  entryRemovals: number;
  history: number;
  indirectHistory: number;
  listRemovals: number;
  noteChanges: number;
  pending: number;
  ratingChanges: number;
  statusChanges: number;
}

export interface RollbackProviderRequest {
  expectedGeneration: Signed64;
  recoveryReason?: string | null;
  retainedArtifactId: string;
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
  attempts: number;
  document: ProposedWrite;
  effectReceipts?: EffectReceipt[];
  error?: string | null;
  id: string;
  outcome?: string | null;
  resolution?: string | null;
  status: WriteStatus;
}

export interface RunDetail {
  coverage?: PlanCoverage | null;
  impact: ReviewImpact;
  mappingRevision?: string | null;
  nextWriteCursor?: string | null;
  request?: PreviewRequest | null;
  run: Run;
  writes: WriteDetail[];
}

export interface RunsPage {
  nextCursor?: string | null;
  runs: Run[];
}

export interface SaveMapping {
  expectedFingerprint: string;
  record: string;
  replaces?: string | null;
}

export interface SaveMappingSourceRequest {
  branch: string;
  displayName: string;
  enabled: boolean;
  expectedFingerprint: string;
  intervalMinutes: number;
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
  sourceId: string;
  status: ScanStatus;
}

export interface SelectConnectionSourcesRequest {
  confirmSynchronizationImpact?: boolean;
  sourceIds: string[];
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

export interface SetIdentifierSettings {
  ignored: string[];
  preferred: string[];
}

export interface SetLock {
  field: Field;
  mode: LockMode;
}

export interface SetMappingSourceEnabledRequest {
  enabled: boolean;
  expectedFingerprint: string;
}

export interface SettingChange {
  value?: string | null;
  variable: string;
}

export interface SetupCode {
  code: string;
}

export interface SetupOidc {
  client?: OidcClient | null;
  code: string;
}

export interface SetupPassword {
  code: string;
  credentials: Credentials;
}

export interface SignInSettings {
  clientId?: string | null;
  hasPassword: boolean;
  hasSecret: boolean;
  issuer?: string | null;
  managed: boolean;
  ownerLinked: boolean;
}

export interface Start {
  preview: boolean;
}

export interface StartAuthenticationRequest {
  method: string;
  values: AdapterSettingRequest[];
}

export type TimelineFilter = (typeof TimelineFilter)[keyof typeof TimelineFilter];

export const TimelineFilter = {
  highlights: "highlights",
  all: "all",
  incoming: "incoming",
  review: "review",
  attention: "attention",
} as const;

export interface TrustProviderSourceRequest {
  checks?: ProviderSourceChecks | null;
  publisher?: ProviderPublisher | null;
  repositoryUrl: string;
  trustExecution?: boolean;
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

export interface UpdatePolicy {
  policy: PolicyDraft;
  revision: number;
}

export interface UpdateProviderRequest {
  indexDigest: string;
  version: string;
}

export interface WritesPage {
  nextCursor?: string | null;
  writes: WriteDetail[];
}

export type ListActivityParams = {
  filter?: TimelineFilter;
  cursor?: string;
  from?: number;
  until?: number;
};

export type AuditHistoryParams = {
  before?: number;
  limit?: number;
  search?: string;
  resource?: string;
  failed?: boolean;
};

export type ListLogsParams = {
  before?: string;
  after?: string;
  limit?: number;
};

export type StreamLogsParams = {
  after?: string;
};

export type QueryMappingsParams = {
  expectedFingerprint?: string;
  source?: string;
  search?: string;
  canonicalStatement?: string;
  claimId?: string;
  operator?: MappingOperator;
  endpoint?: string;
  catalogOnly?: boolean;
  limit?: number;
  cursor?: string;
};

export type MappingEntriesParams = {
  search: string;
};

export type MappingPositionsParams = {
  reference: string;
  target: string;
  cursor?: string;
};

export type CheckpointsParams = {
  cursor?: string;
};

export type GetCatalogParams = {
  parent?: string;
  descendants?: boolean;
  search?: string;
  filter?: string;
  limit?: number;
  cursor?: string;
};

export type ItemEventsParams = {
  before?: string;
};

export type VersionsParams = {
  key?: string;
  before?: number;
  search?: string;
  after?: string;
};

export type FindingsParams = {
  runId?: string;
  cursor?: string;
};

export type FindingItemsParams = {
  cursor?: number;
};

export type RunsParams = {
  policyId?: string;
  status?: RunStatus;
  cursor?: string;
};

export type RunWritesParams = {
  cursor?: string;
};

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

export const getGetActivityUrl = (id: string) => {
  return `/api/v1/activity/${encodeURIComponent(String(id))}`;
};

export const getActivity = async (
  id: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ActivityDetail> => {
  return generatedFetch<ActivityDetail>(getGetActivityUrl(id), {
    ...options,
    method: "GET",
  });
};

export const getAuditHistoryUrl = (params?: AuditHistoryParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0 ? `/api/v1/admin/audit?${stringifiedParams}` : `/api/v1/admin/audit`;
};

export const auditHistory = async (
  params?: AuditHistoryParams,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<AuditEvent[]> => {
  return generatedFetch<AuditEvent[]>(getAuditHistoryUrl(params), {
    ...options,
    method: "GET",
  });
};

export const getListBackupsUrl = () => {
  return `/api/v1/admin/backups`;
};

export const listBackups = async (options?: Parameters<typeof generatedFetch>[1]): Promise<BackupRun[]> => {
  return generatedFetch<BackupRun[]>(getListBackupsUrl(), {
    ...options,
    method: "GET",
  });
};

export const getStartBackupUrl = () => {
  return `/api/v1/admin/backups`;
};

export const startBackup = (options?: Parameters<typeof generatedEmptyFetch>[1]) => {
  return generatedEmptyFetch<void>(getStartBackupUrl(), {
    ...options,
    method: "POST",
  });
};

export const getServerOverviewUrl = () => {
  return `/api/v1/admin/overview`;
};

export const serverOverview = async (options?: Parameters<typeof generatedFetch>[1]): Promise<Overview> => {
  return generatedFetch<Overview>(getServerOverviewUrl(), {
    ...options,
    method: "GET",
  });
};

export const getLatestReleaseUrl = () => {
  return `/api/v1/admin/release`;
};

export const latestRelease = async (options?: Parameters<typeof generatedFetch>[1]): Promise<Release> => {
  return generatedFetch<Release>(getLatestReleaseUrl(), {
    ...options,
    method: "POST",
  });
};

export const getLoginUrl = () => {
  return `/api/v1/auth/login`;
};

export const login = (credentials: Credentials, options?: Parameters<typeof generatedEmptyFetch>[1]) => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedEmptyFetch<void>(getLoginUrl(), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(credentials),
  });
};

export const getLogoutUrl = () => {
  return `/api/v1/auth/logout`;
};

export const logout = (options?: Parameters<typeof generatedEmptyFetch>[1]) => {
  return generatedEmptyFetch<void>(getLogoutUrl(), {
    ...options,
    method: "POST",
  });
};

export const getStartOidcUrl = () => {
  return `/api/v1/auth/oidc`;
};

export const startOidc = async (options?: Parameters<typeof generatedFetch>[1]): Promise<LoginRedirect> => {
  return generatedFetch<LoginRedirect>(getStartOidcUrl(), {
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
  setupOidcBody: SetupOidc,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<LoginRedirect> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<LoginRedirect>(getSetupOidcUrl(), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(setupOidcBody),
  });
};

export const getSetupPasswordUrl = () => {
  return `/api/v1/auth/setup/password`;
};

export const setupPassword = (
  setupPasswordBody: SetupPassword,
  options?: Parameters<typeof generatedEmptyFetch>[1],
) => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedEmptyFetch<void>(getSetupPasswordUrl(), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(setupPasswordBody),
  });
};

export const getVerifySetupUrl = () => {
  return `/api/v1/auth/setup/verify`;
};

export const verifySetup = (setupCode: SetupCode, options?: Parameters<typeof generatedEmptyFetch>[1]) => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedEmptyFetch<void>(getVerifySetupUrl(), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(setupCode),
  });
};

export const getSetupWithoutAuthenticationUrl = () => {
  return `/api/v1/auth/setup/without-authentication`;
};

export const setupWithoutAuthentication = (
  setupCode: SetupCode,
  options?: Parameters<typeof generatedEmptyFetch>[1],
) => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedEmptyFetch<void>(getSetupWithoutAuthenticationUrl(), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(setupCode),
  });
};

export const getListConnectionsUrl = () => {
  return `/api/v1/connections`;
};

export const listConnections = async (
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionDirectoryResponse[]> => {
  return generatedFetch<ConnectionDirectoryResponse[]>(getListConnectionsUrl(), {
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
): Promise<ConnectionResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<ConnectionResponse>(getCreateConnectionUrl(), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(createConnectionRequest),
  });
};

export const getRenameConnectionUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}`;
};

export const renameConnection = async (
  connectionId: string,
  renameConnectionRequest: RenameConnectionRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<ConnectionResponse>(getRenameConnectionUrl(connectionId), {
    ...options,
    method: "PATCH",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(renameConnectionRequest),
  });
};

export const getStartAuthenticationUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/authentications`;
};

export const startAuthentication = async (
  connectionId: string,
  startAuthenticationRequest: StartAuthenticationRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<AuthenticationStepResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<AuthenticationStepResponse>(getStartAuthenticationUrl(connectionId), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(startAuthenticationRequest),
  });
};

export const getCancelAuthenticationUrl = (connectionId: string, authenticationId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/authentications/${encodeURIComponent(String(authenticationId))}/cancellation`;
};

export const cancelAuthentication = async (
  connectionId: string,
  authenticationId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<AuthenticationStepResponse> => {
  return generatedFetch<AuthenticationStepResponse>(getCancelAuthenticationUrl(connectionId, authenticationId), {
    ...options,
    method: "POST",
  });
};

export const getContinueAuthenticationUrl = (connectionId: string, authenticationId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/authentications/${encodeURIComponent(String(authenticationId))}/continuation`;
};

export const continueAuthentication = async (
  connectionId: string,
  authenticationId: string,
  continueAuthenticationRequest: ContinueAuthenticationRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<AuthenticationStepResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<AuthenticationStepResponse>(getContinueAuthenticationUrl(connectionId, authenticationId), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(continueAuthenticationRequest),
  });
};

export const getReconfigureConnectionUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/configuration`;
};

export const reconfigureConnection = async (
  connectionId: string,
  reconfigureConnectionRequest: ReconfigureConnectionRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<ConnectionResponse>(getReconfigureConnectionUrl(connectionId), {
    ...options,
    method: "PUT",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(reconfigureConnectionRequest),
  });
};

export const getDeleteConnectionUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/deletion`;
};

export const deleteConnection = async (
  connectionId: string,
  deleteConnectionRequest: DeleteConnectionRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionDeletionImpactResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<ConnectionDeletionImpactResponse>(getDeleteConnectionUrl(connectionId), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(deleteConnectionRequest),
  });
};

export const getGetConnectionDeletionImpactUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/deletion-impact`;
};

export const getConnectionDeletionImpact = async (
  connectionId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionDeletionImpactResponse> => {
  return generatedFetch<ConnectionDeletionImpactResponse>(getGetConnectionDeletionImpactUrl(connectionId), {
    ...options,
    method: "GET",
  });
};

export const getGetSourceDiscoveryUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/discovery`;
};

export const getSourceDiscovery = async (
  connectionId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionDiscovery | null> => {
  return generatedFetch<ConnectionDiscovery | null>(getGetSourceDiscoveryUrl(connectionId), {
    ...options,
    method: "GET",
  });
};

export const getStartSourceDiscoveryUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/discovery`;
};

export const startSourceDiscovery = async (
  connectionId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionDiscovery> => {
  return generatedFetch<ConnectionDiscovery>(getStartSourceDiscoveryUrl(connectionId), {
    ...options,
    method: "POST",
  });
};

export const getCancelSourceDiscoveryUrl = (connectionId: string, discoveryId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/discovery/${encodeURIComponent(String(discoveryId))}/cancellation`;
};

export const cancelSourceDiscovery = async (
  connectionId: string,
  discoveryId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionDiscovery> => {
  return generatedFetch<ConnectionDiscovery>(getCancelSourceDiscoveryUrl(connectionId, discoveryId), {
    ...options,
    method: "POST",
  });
};

export const getInspectConnectionUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/inspection`;
};

export const inspectConnection = async (
  connectionId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionInspectionResponse> => {
  return generatedFetch<ConnectionInspectionResponse>(getInspectConnectionUrl(connectionId), {
    ...options,
    method: "GET",
  });
};

export const getListConnectionSourcesUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/sources`;
};

export const listConnectionSources = async (
  connectionId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionSourceResponse[]> => {
  return generatedFetch<ConnectionSourceResponse[]>(getListConnectionSourcesUrl(connectionId), {
    ...options,
    method: "GET",
  });
};

export const getSelectConnectionSourcesUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/sources`;
};

export const selectConnectionSources = async (
  connectionId: string,
  selectConnectionSourcesRequest: SelectConnectionSourcesRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionSourceResponse[]> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<ConnectionSourceResponse[]>(getSelectConnectionSourcesUrl(connectionId), {
    ...options,
    method: "PUT",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(selectConnectionSourcesRequest),
  });
};

export const getGetCallbackEndpointUrl = (id: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(id))}/callback-endpoint`;
};

export const getCallbackEndpoint = async (
  id: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<CallbackEndpoint> => {
  return generatedFetch<CallbackEndpoint>(getGetCallbackEndpointUrl(id), {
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
): Promise<LogPageResponse> => {
  return generatedFetch<LogPageResponse>(getListLogsUrl(params), {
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
  return generatedEventStreamFetch<LogEntryResponse>(getStreamLogsUrl(params), {
    ...options,
    method: "GET",
  });
};

export const getQueryMappingsUrl = (params?: QueryMappingsParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0 ? `/api/v1/mappings?${stringifiedParams}` : `/api/v1/mappings`;
};

export const queryMappings = async (
  params?: QueryMappingsParams,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingPage> => {
  return generatedFetch<MappingPage>(getQueryMappingsUrl(params), {
    ...options,
    method: "GET",
  });
};

export const getSaveMappingUrl = () => {
  return `/api/v1/mappings`;
};

export const saveMapping = async (
  saveMappingBody: SaveMapping,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingStateResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<MappingStateResponse>(getSaveMappingUrl(), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(saveMappingBody),
  });
};

export const getCheckMappingUrl = () => {
  return `/api/v1/mappings/check`;
};

export const checkMapping = async (
  checkMappingRequest: CheckMappingRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingCheck> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<MappingCheck>(getCheckMappingUrl(), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(checkMappingRequest),
  });
};

export const getMappingEntriesUrl = (params: MappingEntriesParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0 ? `/api/v1/mappings/entries?${stringifiedParams}` : `/api/v1/mappings/entries`;
};

export const mappingEntries = async (
  params: MappingEntriesParams,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingEntry[]> => {
  return generatedFetch<MappingEntry[]>(getMappingEntriesUrl(params), {
    ...options,
    method: "GET",
  });
};

export const getMappingPositionsUrl = (params: MappingPositionsParams) => {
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

export const mappingPositions = async (
  params: MappingPositionsParams,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingPositions> => {
  return generatedFetch<MappingPositions>(getMappingPositionsUrl(params), {
    ...options,
    method: "GET",
  });
};

export const getMappingSourcesUrl = () => {
  return `/api/v1/mappings/sources`;
};

export const mappingSources = async (
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingSourcesResponse> => {
  return generatedFetch<MappingSourcesResponse>(getMappingSourcesUrl(), {
    ...options,
    method: "GET",
  });
};

export const getCreateMappingSourceUrl = () => {
  return `/api/v1/mappings/sources`;
};

export const createMappingSource = async (
  saveMappingSourceRequest: SaveMappingSourceRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingStateResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<MappingStateResponse>(getCreateMappingSourceUrl(), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(saveMappingSourceRequest),
  });
};

export const getExportLocalMappingsUrl = () => {
  return `/api/v1/mappings/sources/local/export`;
};

export const exportLocalMappings = (options?: Parameters<typeof generatedTextFetch>[1]) => {
  return generatedTextFetch<string>(getExportLocalMappingsUrl(), {
    ...options,
    method: "GET",
  });
};

export const getOrderMappingSourcesUrl = () => {
  return `/api/v1/mappings/sources/order`;
};

export const orderMappingSources = async (
  orderMappingSourcesBody: OrderMappingSources,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingStateResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<MappingStateResponse>(getOrderMappingSourcesUrl(), {
    ...options,
    method: "PUT",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(orderMappingSourcesBody),
  });
};

export const getUpdateMappingSourceUrl = (sourceId: string) => {
  return `/api/v1/mappings/sources/${encodeURIComponent(String(sourceId))}`;
};

export const updateMappingSource = async (
  sourceId: string,
  saveMappingSourceRequest: SaveMappingSourceRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingStateResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<MappingStateResponse>(getUpdateMappingSourceUrl(sourceId), {
    ...options,
    method: "PUT",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(saveMappingSourceRequest),
  });
};

export const getDeleteMappingSourceUrl = (sourceId: string) => {
  return `/api/v1/mappings/sources/${encodeURIComponent(String(sourceId))}`;
};

export const deleteMappingSource = async (
  sourceId: string,
  expectedFingerprintRequest: ExpectedFingerprintRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingStateResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<MappingStateResponse>(getDeleteMappingSourceUrl(sourceId), {
    ...options,
    method: "DELETE",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(expectedFingerprintRequest),
  });
};

export const getSetMappingSourceEnabledUrl = (sourceId: string) => {
  return `/api/v1/mappings/sources/${encodeURIComponent(String(sourceId))}/enabled`;
};

export const setMappingSourceEnabled = async (
  sourceId: string,
  setMappingSourceEnabledRequest: SetMappingSourceEnabledRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingStateResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<MappingStateResponse>(getSetMappingSourceEnabledUrl(sourceId), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(setMappingSourceEnabledRequest),
  });
};

export const getRefreshMappingSourceUrl = (sourceId: string) => {
  return `/api/v1/mappings/sources/${encodeURIComponent(String(sourceId))}/refresh`;
};

export const refreshMappingSource = async (
  sourceId: string,
  expectedFingerprintRequest: ExpectedFingerprintRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingStateResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<MappingStateResponse>(getRefreshMappingSourceUrl(sourceId), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(expectedFingerprintRequest),
  });
};

export const getMappingStateUrl = () => {
  return `/api/v1/mappings/state`;
};

export const mappingState = async (options?: Parameters<typeof generatedFetch>[1]): Promise<MappingStateResponse> => {
  return generatedFetch<MappingStateResponse>(getMappingStateUrl(), {
    ...options,
    method: "GET",
  });
};

export const getDeleteMappingUrl = (claimId: string) => {
  return `/api/v1/mappings/${encodeURIComponent(String(claimId))}`;
};

export const deleteMapping = async (
  claimId: string,
  expectedFingerprintRequest: ExpectedFingerprintRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingStateResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<MappingStateResponse>(getDeleteMappingUrl(claimId), {
    ...options,
    method: "DELETE",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(expectedFingerprintRequest),
  });
};

export const getDecideMappingUrl = (claimId: string) => {
  return `/api/v1/mappings/${encodeURIComponent(String(claimId))}/decision`;
};

export const decideMapping = async (
  claimId: string,
  decideMappingRequest: DecideMappingRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingStateResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<MappingStateResponse>(getDecideMappingUrl(claimId), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(decideMappingRequest),
  });
};

export const getRevertMappingUrl = (claimId: string) => {
  return `/api/v1/mappings/${encodeURIComponent(String(claimId))}/revert`;
};

export const revertMapping = async (
  claimId: string,
  expectedFingerprintRequest: ExpectedFingerprintRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingStateResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<MappingStateResponse>(getRevertMappingUrl(claimId), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(expectedFingerprintRequest),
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

export const getClearNotificationsUrl = () => {
  return `/api/v1/notifications/clear`;
};

export const clearNotifications = (options?: Parameters<typeof generatedEmptyFetch>[1]) => {
  return generatedEmptyFetch<void>(getClearNotificationsUrl(), {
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
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedEmptyFetch<void>(getReadNotificationsUrl(), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(readNotificationsBody),
  });
};

export const getActNotificationUrl = (id: string) => {
  return `/api/v1/notifications/${encodeURIComponent(String(id))}`;
};

export const actNotification = (
  id: string,
  noticeAction: NoticeAction,
  options?: Parameters<typeof generatedEmptyFetch>[1],
) => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedEmptyFetch<void>(getActNotificationUrl(id), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(noticeAction),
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
): Promise<ProviderSourceResponse[]> => {
  return generatedFetch<ProviderSourceResponse[]>(getListProviderSourcesUrl(), {
    ...options,
    method: "GET",
  });
};

export const getTrustProviderSourceUrl = () => {
  return `/api/v1/provider-sources`;
};

export const trustProviderSource = async (
  trustProviderSourceRequest: TrustProviderSourceRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ProviderSourceResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<ProviderSourceResponse>(getTrustProviderSourceUrl(), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(trustProviderSourceRequest),
  });
};

export const getRemoveProviderSourceUrl = (sourceId: string) => {
  return `/api/v1/provider-sources/${encodeURIComponent(String(sourceId))}`;
};

export const removeProviderSource = (sourceId: string, options?: Parameters<typeof generatedEmptyFetch>[1]) => {
  return generatedEmptyFetch<void>(getRemoveProviderSourceUrl(sourceId), {
    ...options,
    method: "DELETE",
  });
};

export const getChangeProviderSourceChecksUrl = (sourceId: string) => {
  return `/api/v1/provider-sources/${encodeURIComponent(String(sourceId))}/checks`;
};

export const changeProviderSourceChecks = async (
  sourceId: string,
  providerSourceChecks: ProviderSourceChecks,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ProviderSourceResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<ProviderSourceResponse>(getChangeProviderSourceChecksUrl(sourceId), {
    ...options,
    method: "PUT",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(providerSourceChecks),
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
): Promise<ProviderReleaseInspectionResponse> => {
  return generatedFetch<ProviderReleaseInspectionResponse>(
    getInspectProviderReleaseUrl(sourceId, providerId, version),
    {
      ...options,
      method: "GET",
    },
  );
};

export const getRefreshProviderSourceUrl = (sourceId: string) => {
  return `/api/v1/provider-sources/${encodeURIComponent(String(sourceId))}/refresh`;
};

export const refreshProviderSource = async (
  sourceId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ProviderSourceResponse> => {
  return generatedFetch<ProviderSourceResponse>(getRefreshProviderSourceUrl(sourceId), {
    ...options,
    method: "POST",
  });
};

export const getChangeProviderSourceTrustUrl = (sourceId: string) => {
  return `/api/v1/provider-sources/${encodeURIComponent(String(sourceId))}/trust`;
};

export const changeProviderSourceTrust = async (
  sourceId: string,
  changeProviderSourceTrustRequest: ChangeProviderSourceTrustRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ProviderSourceResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<ProviderSourceResponse>(getChangeProviderSourceTrustUrl(sourceId), {
    ...options,
    method: "PUT",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(changeProviderSourceTrustRequest),
  });
};

export const getListProvidersUrl = () => {
  return `/api/v1/providers`;
};

export const listProviders = async (options?: Parameters<typeof generatedFetch>[1]): Promise<ProviderResponse[]> => {
  return generatedFetch<ProviderResponse[]>(getListProvidersUrl(), {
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
): Promise<ProviderResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<ProviderResponse>(getInstallProviderUrl(), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(installProviderRequest),
  });
};

export const getRemoveProviderUrl = (providerId: string) => {
  return `/api/v1/providers/${encodeURIComponent(String(providerId))}`;
};

export const removeProvider = (providerId: string, options?: Parameters<typeof generatedEmptyFetch>[1]) => {
  return generatedEmptyFetch<void>(getRemoveProviderUrl(providerId), {
    ...options,
    method: "DELETE",
  });
};

export const getProviderHistoryUrl = (providerId: string) => {
  return `/api/v1/providers/${encodeURIComponent(String(providerId))}/history`;
};

export const providerHistory = async (
  providerId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ProviderHistoryResponse> => {
  return generatedFetch<ProviderHistoryResponse>(getProviderHistoryUrl(providerId), {
    ...options,
    method: "GET",
  });
};

export const getRollbackProviderUrl = (providerId: string) => {
  return `/api/v1/providers/${encodeURIComponent(String(providerId))}/rollback`;
};

export const rollbackProvider = async (
  providerId: string,
  rollbackProviderRequest: RollbackProviderRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ProviderResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<ProviderResponse>(getRollbackProviderUrl(providerId), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(rollbackProviderRequest),
  });
};

export const getUpdateProviderUrl = (providerId: string) => {
  return `/api/v1/providers/${encodeURIComponent(String(providerId))}/update`;
};

export const updateProvider = async (
  providerId: string,
  updateProviderRequest: UpdateProviderRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ProviderResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<ProviderResponse>(getUpdateProviderUrl(providerId), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(updateProviderRequest),
  });
};

export const getChangeProviderUpdatePolicyUrl = (providerId: string) => {
  return `/api/v1/providers/${encodeURIComponent(String(providerId))}/update-policy`;
};

export const changeProviderUpdatePolicy = async (
  providerId: string,
  changeProviderUpdatePolicyRequest: ChangeProviderUpdatePolicyRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ProviderResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<ProviderResponse>(getChangeProviderUpdatePolicyUrl(providerId), {
    ...options,
    method: "PUT",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(changeProviderUpdatePolicyRequest),
  });
};

export const getInstanceSettingsUrl = () => {
  return `/api/v1/settings/instance`;
};

export const instanceSettings = async (options?: Parameters<typeof generatedFetch>[1]): Promise<InstanceSettings> => {
  return generatedFetch<InstanceSettings>(getInstanceSettingsUrl(), {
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
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<InstanceSettings>(getUpdateInstanceSettingsUrl(), {
    ...options,
    method: "PUT",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(updateInstanceSettingsBody),
  });
};

export const getSignInSettingsUrl = () => {
  return `/api/v1/settings/sign-in`;
};

export const signInSettings = async (options?: Parameters<typeof generatedFetch>[1]): Promise<SignInSettings> => {
  return generatedFetch<SignInSettings>(getSignInSettingsUrl(), {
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
): Promise<LoginRedirect> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<LoginRedirect>(getConnectOidcUrl(), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(oidcClient),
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

export const getChangePasswordUrl = () => {
  return `/api/v1/settings/sign-in/password`;
};

export const changePassword = (
  changePasswordBody: ChangePassword,
  options?: Parameters<typeof generatedEmptyFetch>[1],
) => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedEmptyFetch<void>(getChangePasswordUrl(), {
    ...options,
    method: "PUT",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(changePasswordBody),
  });
};

export const getAddPasswordUrl = () => {
  return `/api/v1/settings/sign-in/password`;
};

export const addPassword = (credentials: Credentials, options?: Parameters<typeof generatedEmptyFetch>[1]) => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedEmptyFetch<void>(getAddPasswordUrl(), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(credentials),
  });
};

export const getGetDirectoryArtworkUrl = (
  sourceId: string,
  scope: string,
  assetNamespace: string,
  assetValue: string,
) => {
  return `/api/v1/sources/${encodeURIComponent(String(sourceId))}/artwork/${encodeURIComponent(String(scope))}/${encodeURIComponent(String(assetNamespace))}/${encodeURIComponent(String(assetValue))}`;
};

export const getDirectoryArtwork = (
  sourceId: string,
  scope: string,
  assetNamespace: string,
  assetValue: string,
  options?: Parameters<typeof generatedBinaryFetch>[1],
) => {
  return generatedBinaryFetch<BinaryAssetBody>(getGetDirectoryArtworkUrl(sourceId, scope, assetNamespace, assetValue), {
    ...options,
    method: "GET",
  });
};

export const getCheckpointsUrl = (sourceId: string, params?: CheckpointsParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0
    ? `/api/v1/sources/${encodeURIComponent(String(sourceId))}/checkpoints?${stringifiedParams}`
    : `/api/v1/sources/${encodeURIComponent(String(sourceId))}/checkpoints`;
};

export const checkpoints = async (
  sourceId: string,
  params?: CheckpointsParams,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<Checkpoint[]> => {
  return generatedFetch<Checkpoint[]>(getCheckpointsUrl(sourceId, params), {
    ...options,
    method: "GET",
  });
};

export const getIdentifierSettingsUrl = (sourceId: string) => {
  return `/api/v1/sources/${encodeURIComponent(String(sourceId))}/identifiers`;
};

export const identifierSettings = async (
  sourceId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<IdentifierSettings> => {
  return generatedFetch<IdentifierSettings>(getIdentifierSettingsUrl(sourceId), {
    ...options,
    method: "GET",
  });
};

export const getSetIdentifierSettingsUrl = (sourceId: string) => {
  return `/api/v1/sources/${encodeURIComponent(String(sourceId))}/identifiers`;
};

export const setIdentifierSettings = async (
  sourceId: string,
  setIdentifierSettingsBody: SetIdentifierSettings,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<IdentifierSettings> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<IdentifierSettings>(getSetIdentifierSettingsUrl(sourceId), {
    ...options,
    method: "PUT",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(setIdentifierSettingsBody),
  });
};

export const getGetCatalogUrl = (sourceId: string, params?: GetCatalogParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0
    ? `/api/v1/sources/${encodeURIComponent(String(sourceId))}/items?${stringifiedParams}`
    : `/api/v1/sources/${encodeURIComponent(String(sourceId))}/items`;
};

export const getCatalog = async (
  sourceId: string,
  params?: GetCatalogParams,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<Page> => {
  return generatedFetch<Page>(getGetCatalogUrl(sourceId, params), {
    ...options,
    method: "GET",
  });
};

export const getCatalogFiltersUrl = (sourceId: string) => {
  return `/api/v1/sources/${encodeURIComponent(String(sourceId))}/items/filters`;
};

export const catalogFilters = async (
  sourceId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<CatalogFilter[]> => {
  return generatedFetch<CatalogFilter[]>(getCatalogFiltersUrl(sourceId), {
    ...options,
    method: "GET",
  });
};

export const getGetItemUrl = (sourceId: string, key: string) => {
  return `/api/v1/sources/${encodeURIComponent(String(sourceId))}/items/${encodeURIComponent(String(key))}`;
};

export const getItem = async (
  sourceId: string,
  key: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<Item> => {
  return generatedFetch<Item>(getGetItemUrl(sourceId, key), {
    ...options,
    method: "GET",
  });
};

export const getEditItemUrl = (sourceId: string, key: string) => {
  return `/api/v1/sources/${encodeURIComponent(String(sourceId))}/items/${encodeURIComponent(String(key))}/edits`;
};

export const editItem = async (
  sourceId: string,
  key: string,
  edit: Edit,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<RunDetail> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<RunDetail>(getEditItemUrl(sourceId, key), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(edit),
  });
};

export const getItemEventsUrl = (sourceId: string, key: string, params?: ItemEventsParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0
    ? `/api/v1/sources/${encodeURIComponent(String(sourceId))}/items/${encodeURIComponent(String(key))}/events?${stringifiedParams}`
    : `/api/v1/sources/${encodeURIComponent(String(sourceId))}/items/${encodeURIComponent(String(key))}/events`;
};

export const itemEvents = async (
  sourceId: string,
  key: string,
  params?: ItemEventsParams,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<EventPage> => {
  return generatedFetch<EventPage>(getItemEventsUrl(sourceId, key, params), {
    ...options,
    method: "GET",
  });
};

export const getItemIdentifiersUrl = (sourceId: string, key: string) => {
  return `/api/v1/sources/${encodeURIComponent(String(sourceId))}/items/${encodeURIComponent(String(key))}/identifiers`;
};

export const itemIdentifiers = async (
  sourceId: string,
  key: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ItemIdentifiers> => {
  return generatedFetch<ItemIdentifiers>(getItemIdentifiersUrl(sourceId, key), {
    ...options,
    method: "GET",
  });
};

export const getItemLocksUrl = (sourceId: string, key: string) => {
  return `/api/v1/sources/${encodeURIComponent(String(sourceId))}/items/${encodeURIComponent(String(key))}/locks`;
};

export const itemLocks = async (
  sourceId: string,
  key: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<Lock[]> => {
  return generatedFetch<Lock[]>(getItemLocksUrl(sourceId, key), {
    ...options,
    method: "GET",
  });
};

export const getSetLockUrl = (sourceId: string, key: string) => {
  return `/api/v1/sources/${encodeURIComponent(String(sourceId))}/items/${encodeURIComponent(String(key))}/locks`;
};

export const setLock = async (
  sourceId: string,
  key: string,
  setLockBody: SetLock,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<Lock> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<Lock>(getSetLockUrl(sourceId, key), {
    ...options,
    method: "PUT",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(setLockBody),
  });
};

export const getRemoveLockUrl = (sourceId: string, key: string) => {
  return `/api/v1/sources/${encodeURIComponent(String(sourceId))}/items/${encodeURIComponent(String(key))}/locks`;
};

export const removeLock = (
  sourceId: string,
  key: string,
  field: Field,
  options?: Parameters<typeof generatedEmptyFetch>[1],
) => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedEmptyFetch<void>(getRemoveLockUrl(sourceId, key), {
    ...options,
    method: "DELETE",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(field),
  });
};

export const getItemMappingsUrl = (sourceId: string, key: string) => {
  return `/api/v1/sources/${encodeURIComponent(String(sourceId))}/items/${encodeURIComponent(String(key))}/mappings`;
};

export const itemMappings = async (
  sourceId: string,
  key: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ItemMapping[]> => {
  return generatedFetch<ItemMapping[]>(getItemMappingsUrl(sourceId, key), {
    ...options,
    method: "GET",
  });
};

export const getGetBinaryAssetUrl = (
  sourceId: string,
  providerItemValue: string,
  assetNamespace: string,
  assetValue: string,
) => {
  return `/api/v1/sources/${encodeURIComponent(String(sourceId))}/items/${encodeURIComponent(String(providerItemValue))}/artwork/${encodeURIComponent(String(assetNamespace))}/${encodeURIComponent(String(assetValue))}`;
};

export const getBinaryAsset = (
  sourceId: string,
  providerItemValue: string,
  assetNamespace: string,
  assetValue: string,
  options?: Parameters<typeof generatedBinaryFetch>[1],
) => {
  return generatedBinaryFetch<BinaryAssetBody>(
    getGetBinaryAssetUrl(sourceId, providerItemValue, assetNamespace, assetValue),
    {
      ...options,
      method: "GET",
    },
  );
};

export const getProfileUrl = (sourceId: string) => {
  return `/api/v1/sources/${encodeURIComponent(String(sourceId))}/profile`;
};

export const profile = async (sourceId: string, options?: Parameters<typeof generatedFetch>[1]): Promise<Profile> => {
  return generatedFetch<Profile>(getProfileUrl(sourceId), {
    ...options,
    method: "GET",
  });
};

export const getStartScanUrl = (sourceId: string) => {
  return `/api/v1/sources/${encodeURIComponent(String(sourceId))}/scans`;
};

export const startScan = async (sourceId: string, options?: Parameters<typeof generatedFetch>[1]): Promise<Scan> => {
  return generatedFetch<Scan>(getStartScanUrl(sourceId), {
    ...options,
    method: "POST",
  });
};

export const getLatestScanUrl = (sourceId: string) => {
  return `/api/v1/sources/${encodeURIComponent(String(sourceId))}/scans/latest`;
};

export const latestScan = async (
  sourceId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<Scan | null> => {
  return generatedFetch<Scan | null>(getLatestScanUrl(sourceId), {
    ...options,
    method: "GET",
  });
};

export const getVersionsUrl = (sourceId: string, params?: VersionsParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0
    ? `/api/v1/sources/${encodeURIComponent(String(sourceId))}/versions?${stringifiedParams}`
    : `/api/v1/sources/${encodeURIComponent(String(sourceId))}/versions`;
};

export const versions = async (
  sourceId: string,
  params?: VersionsParams,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ItemVersion[]> => {
  return generatedFetch<ItemVersion[]>(getVersionsUrl(sourceId, params), {
    ...options,
    method: "GET",
  });
};

export const getFindingsUrl = (params?: FindingsParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0 ? `/api/v1/sync/findings?${stringifiedParams}` : `/api/v1/sync/findings`;
};

export const findings = async (
  params?: FindingsParams,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<FindingsPage> => {
  return generatedFetch<FindingsPage>(getFindingsUrl(params), {
    ...options,
    method: "GET",
  });
};

export const getFindingItemsUrl = (id: string, params?: FindingItemsParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0
    ? `/api/v1/sync/findings/${encodeURIComponent(String(id))}/items?${stringifiedParams}`
    : `/api/v1/sync/findings/${encodeURIComponent(String(id))}/items`;
};

export const findingItems = async (
  id: string,
  params?: FindingItemsParams,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<FindingItemsPage> => {
  return generatedFetch<FindingItemsPage>(getFindingItemsUrl(id, params), {
    ...options,
    method: "GET",
  });
};

export const getPoliciesUrl = () => {
  return `/api/v1/sync/policies`;
};

export const policies = async (options?: Parameters<typeof generatedFetch>[1]): Promise<Policy[]> => {
  return generatedFetch<Policy[]>(getPoliciesUrl(), {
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
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<Policy>(getCreatePolicyUrl(), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(policyDraft),
  });
};

export const getUpdatePolicyUrl = (id: string) => {
  return `/api/v1/sync/policies/${encodeURIComponent(String(id))}`;
};

export const updatePolicy = async (
  id: string,
  updatePolicyBody: UpdatePolicy,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<Policy> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<Policy>(getUpdatePolicyUrl(id), {
    ...options,
    method: "PUT",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(updatePolicyBody),
  });
};

export const getRemovePolicyUrl = (id: string) => {
  return `/api/v1/sync/policies/${encodeURIComponent(String(id))}`;
};

export const removePolicy = (id: string, options?: Parameters<typeof generatedEmptyFetch>[1]) => {
  return generatedEmptyFetch<void>(getRemovePolicyUrl(id), {
    ...options,
    method: "DELETE",
  });
};

export const getStartUrl = (id: string) => {
  return `/api/v1/sync/policies/${encodeURIComponent(String(id))}/runs`;
};

export const start = async (
  id: string,
  startBody: Start,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<RunDetail> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<RunDetail>(getStartUrl(id), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(startBody),
  });
};

export const getPreviewUrl = () => {
  return `/api/v1/sync/preview`;
};

export const preview = async (
  previewRequest: PreviewRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<Preview> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<Preview>(getPreviewUrl(), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(previewRequest),
  });
};

export const getRecoverUrl = () => {
  return `/api/v1/sync/recoveries`;
};

export const recover = async (
  recoveryRequest: RecoveryRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<RunDetail> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<RunDetail>(getRecoverUrl(), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(recoveryRequest),
  });
};

export const getRunsUrl = (params?: RunsParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0 ? `/api/v1/sync/runs?${stringifiedParams}` : `/api/v1/sync/runs`;
};

export const runs = async (params?: RunsParams, options?: Parameters<typeof generatedFetch>[1]): Promise<RunsPage> => {
  return generatedFetch<RunsPage>(getRunsUrl(params), {
    ...options,
    method: "GET",
  });
};

export const getRunUrl = (id: string) => {
  return `/api/v1/sync/runs/${encodeURIComponent(String(id))}`;
};

export const run = async (id: string, options?: Parameters<typeof generatedFetch>[1]): Promise<RunDetail> => {
  return generatedFetch<RunDetail>(getRunUrl(id), {
    ...options,
    method: "GET",
  });
};

export const getCancelUrl = (id: string) => {
  return `/api/v1/sync/runs/${encodeURIComponent(String(id))}/cancel`;
};

export const cancel = (id: string, options?: Parameters<typeof generatedEmptyFetch>[1]) => {
  return generatedEmptyFetch<void>(getCancelUrl(id), {
    ...options,
    method: "POST",
  });
};

export const getResolveAttemptUrl = (id: string) => {
  return `/api/v1/sync/runs/${encodeURIComponent(String(id))}/resolve`;
};

export const resolveAttempt = async (
  id: string,
  resolveAttemptBody: ResolveAttempt,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<RunDetail> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<RunDetail>(getResolveAttemptUrl(id), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(resolveAttemptBody),
  });
};

export const getReviewUrl = (id: string) => {
  return `/api/v1/sync/runs/${encodeURIComponent(String(id))}/review`;
};

export const review = async (
  id: string,
  reviewBody: Review,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<RunDetail> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<RunDetail>(getReviewUrl(id), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(reviewBody),
  });
};

export const getRunWritesUrl = (id: string, params?: RunWritesParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0
    ? `/api/v1/sync/runs/${encodeURIComponent(String(id))}/writes?${stringifiedParams}`
    : `/api/v1/sync/runs/${encodeURIComponent(String(id))}/writes`;
};

export const runWrites = async (
  id: string,
  params?: RunWritesParams,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<WritesPage> => {
  return generatedFetch<WritesPage>(getRunWritesUrl(id, params), {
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
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedEmptyFetch<void>(getCreateUserUrl(), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(credentials),
  });
};

export const getDeleteUserUrl = (id: string) => {
  return `/api/v1/users/${encodeURIComponent(String(id))}`;
};

export const deleteUser = (id: string, options?: Parameters<typeof generatedEmptyFetch>[1]) => {
  return generatedEmptyFetch<void>(getDeleteUserUrl(id), {
    ...options,
    method: "DELETE",
  });
};

export const getSetUserAccessUrl = (id: string) => {
  return `/api/v1/users/${encodeURIComponent(String(id))}/access`;
};

export const setUserAccess = (
  id: string,
  accountAccess: AccountAccess,
  options?: Parameters<typeof generatedEmptyFetch>[1],
) => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedEmptyFetch<void>(getSetUserAccessUrl(id), {
    ...options,
    method: "PUT",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(accountAccess),
  });
};

export const getResetPasswordUrl = (id: string) => {
  return `/api/v1/users/${encodeURIComponent(String(id))}/password`;
};

export const resetPassword = (
  id: string,
  resetPasswordBody: ResetPassword,
  options?: Parameters<typeof generatedEmptyFetch>[1],
) => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedEmptyFetch<void>(getResetPasswordUrl(id), {
    ...options,
    method: "PUT",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(resetPasswordBody),
  });
};

export const getRevokeSessionsUrl = (id: string) => {
  return `/api/v1/users/${encodeURIComponent(String(id))}/sessions`;
};

export const revokeSessions = (id: string, options?: Parameters<typeof generatedEmptyFetch>[1]) => {
  return generatedEmptyFetch<void>(getRevokeSessionsUrl(id), {
    ...options,
    method: "DELETE",
  });
};
