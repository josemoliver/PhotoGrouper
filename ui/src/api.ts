// Types mirror `src-tauri/src/view.rs` and `board::Edit`.
import { invoke } from "@tauri-apps/api/core";

export type GroupKind = "Suggested" | "Manual" | "Loose" | "NeedsReview" | "NotCamera" | "Screenshots";

export interface Photo {
  id: number;
  name: string;
  date: string | null;
  time: string | null;
  excluded: boolean;
  onlineOnly: boolean;
  located: boolean;
  video: boolean;
}

export interface Group {
  id: number;
  kind: GroupKind;
  name: string | null;
  /** Where the photos will go, under the destination. Not for trays. */
  folder: string | null;
  /** A place name, used while `name` is empty. */
  suggested: string | null;
  locked: boolean;
  ready: boolean;
  confidence: "Low" | "Medium" | "High";
  reasons: string[];
  photos: Photo[];
}

export interface View {
  folder: string;
  generation: number;
  sensitivity: number;
  canUndo: boolean;
  canRedo: boolean;
  home: { ask: { lat: number; lon: number; days: number } | null; set: boolean };
  photoCount: number;
  videoCount: number;
  locatedCount: number;
  onlineOnlyCount: number;
  ignoredCount: number;
  errors: string[];
  saveError: string | null;
  groups: Group[];
  naming: Naming;
  destination: string | null;
  pending: Operation | null;
}

export interface DeletePreview {
  id: number;
  photos: number;
  videos: number;
  /** Every file that would go. */
  files: string[];
  blocked: [string, string][];
  kept: string[];
  syncedBy: string | null;
}

export interface Duplicates {
  /** Identical files, the one to keep first. */
  sets: { id: number; path: string; companions: number }[][];
  unchecked: [string, string][];
}

export interface Naming {
  layout: "yearFolder" | "folder" | "yearMonthFolder";
  datePrefix: boolean;
  range: "short" | "full" | "startOnly";
  dayStartsAt: number;
}

export interface Plan {
  id: number;
  folders: { path: string; existing: boolean; photos: number }[];
  photos: number;
  videos: number;
  companions: number;
  renamed: [string, string][];
  blocked: [string, string][];
  warnings: string[];
  problem: string | null;
  destination: string;
  customDestination: boolean;
  copies: boolean;
  /** The date styles applied to the photos being moved. */
  dates: { short: string; full: string; startOnly: string; severalDays: boolean } | null;
}

export interface Operation {
  id: string;
  created: number;
  total: number;
  moved: number;
  interrupted: boolean;
}

export interface Outcome {
  done: number;
  problems: [string, string][];
  stopped: string | null;
  view: View;
}

export type Edit =
  | { type: "rename"; group: number; name: string }
  | { type: "merge"; groups: number[] }
  | { type: "split"; group: number; at: number }
  | { type: "move"; photos: number[]; to: number }
  | { type: "newGroup"; photos: number[] }
  | { type: "exclude"; photos: number[]; excluded: boolean }
  | { type: "setReady"; group: number; ready: boolean }
  | { type: "sensitivity"; step: number }
  | { type: "naming"; naming: Naming };

export const api = {
  chooseFolder: (includeSubfolders: boolean) =>
    invoke<View | null>("choose_folder", { includeSubfolders }),
  openLaunchFolder: () => invoke<View | null>("open_launch_folder"),
  rescan: () => invoke<View>("rescan"),
  cancelScan: () => invoke<void>("cancel_scan"),
  openVideo: (generation: number, id: number) => invoke<void>("open_video", { generation, id }),
  apply: (edit: Edit) => invoke<View>("apply_edit", { edit }),
  answerHome: (accept: boolean, at?: { lat: number; lon: number }) =>
    invoke<View>("answer_home", { accept, at }),
  undo: (redo: boolean) => invoke<View>("undo", { redo }),
  deletePreview: (ids: number[]) => invoke<DeletePreview>("delete_preview", { ids }),
  deleteFiles: (id: number, permanent: boolean) =>
    invoke<Outcome>("delete_files", { id, permanent }),
  findDuplicates: () => invoke<Duplicates>("find_duplicates"),
  buildPlan: () => invoke<Plan>("build_plan"),
  chooseDestination: () => invoke<View | null>("choose_destination"),
  useOpenedFolder: () => invoke<View>("use_opened_folder"),
  executePlan: (id: number) => invoke<Outcome>("execute_plan", { id }),
  history: () => invoke<Operation[]>("history"),
  undoOperation: (id: string) => invoke<Outcome>("undo_operation", { id }),
  resumeOperation: (id: string) => invoke<Outcome>("resume_operation", { id }),
  dismissOperation: (id: string) => invoke<Outcome>("dismiss_operation", { id }),
};

export const imageUrl = (kind: "thumb" | "full" | "video", generation: number, id: number) =>
  `http://photo.localhost/${kind}/${generation}/${id}`;
