export type WorkflowState =
  | "idle"
  | "capturing"
  | "transcribing"
  | "inserting"
  | "recoverable_failure";

export interface PermissionSnapshot {
  microphone: "unknown" | "not_determined" | "granted" | "denied" | "restricted";
  accessibility: "unknown" | "not_determined" | "granted" | "denied" | "restricted" | "not_required";
}

export interface ModelSnapshot {
  id: string;
  label: string;
  bytes: number;
  installed: boolean;
  recommended: boolean;
}

export interface HistoryItem {
  id: string;
  createdAt: string;
  state: string;
  rawText: string | null;
  finalText: string | null;
  errorCode: string | null;
}

export interface AppSnapshot {
  platform: string;
  workflow: WorkflowState;
  activeJobId: string | null;
  permissions: PermissionSnapshot;
  models: ModelSnapshot[];
  activeModel: string;
  cleanupMode: "raw" | "polish" | "concise" | "professional";
  hasApiKey: boolean;
  history: HistoryItem[];
  statusMessage: string;
}

export interface ProgressEvent {
  stage: string;
  message: string;
  progress?: number;
}

