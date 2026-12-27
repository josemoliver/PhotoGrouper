// Pure view logic, kept apart from React so it can be tested.
import type { Group, Photo } from "./api";

export function title(group: Group): string {
  switch (group.kind) {
    case "Loose":
      return "Loose photos";
    case "NeedsReview":
      return "Needs review";
    case "NotCamera":
      return "Not from a camera";
    case "Screenshots":
      return "Screenshots";
    default:
      return group.name ?? group.suggested ?? "Untitled";
  }
}

export const count = (n: number) => `${n} photo${n === 1 ? "" : "s"}`;

export const isTray = (g: Group) =>
  g.kind === "Loose" ||
  g.kind === "NeedsReview" ||
  g.kind === "NotCamera" ||
  g.kind === "Screenshots";

export function dateRange(photos: Photo[]): string {
  let first: string | null = null;
  let last: string | null = null;
  for (const { date } of photos) {
    if (!date) continue;
    if (!first || date < first) first = date;
    if (!last || date > last) last = date;
  }
  if (!first) return "No date";
  return first === last ? first : `${first} to ${last}`;
}

/** Up to `count` photos spread across the group. */
export function representatives(photos: Photo[], count = 4): Photo[] {
  if (photos.length <= count) return photos;
  return Array.from(
    { length: count },
    (_, i) => photos[Math.round((i * (photos.length - 1)) / (count - 1))]!,
  );
}

export type Row = { kind: "day"; label: string; ids: number[] } | { kind: "photos"; photos: Photo[] };

/** Day headings followed by rows of at most `columns` photos. */
export function rows(photos: Photo[], columns: number): Row[] {
  const out: Row[] = [];
  let day: string | null | undefined;
  let current: Photo[] = [];
  let ids: number[] = [];
  for (const photo of photos) {
    if (photo.date !== day) {
      day = photo.date;
      ids = [];
      out.push({ kind: "day", label: day ?? "No date", ids });
      current = [];
    }
    if (current.length === 0 || current.length === columns) {
      current = [];
      out.push({ kind: "photos", photos: current });
    }
    current.push(photo);
    ids.push(photo.id);
  }
  return out;
}

export interface Selection {
  ids: ReadonlySet<number>;
  /** Where a Shift range starts. */
  anchor: number | null;
  focus: number | null;
}

export const noSelection: Selection = { ids: new Set(), anchor: null, focus: null };

export function select(
  selection: Selection,
  order: number[],
  id: number,
  mode: "replace" | "toggle" | "range",
): Selection {
  if (mode === "toggle") {
    const ids = new Set(selection.ids);
    if (!ids.delete(id)) ids.add(id);
    return { ids, anchor: id, focus: id };
  }
  const anchor = selection.anchor;
  if (mode === "range" && anchor !== null && order.includes(anchor)) {
    const [a, b] = [order.indexOf(anchor), order.indexOf(id)].sort((x, y) => x - y);
    return { ids: new Set(order.slice(a, b! + 1)), anchor, focus: id };
  }
  return { ids: new Set([id]), anchor: id, focus: id };
}

/** Adds every one of `ids` to the selection, or removes them if all are already in it. */
export function toggleAll(selection: Selection, ids: number[]): Selection {
  const all = ids.every((id) => selection.ids.has(id));
  const next = new Set(selection.ids);
  for (const id of ids) {
    if (all) next.delete(id);
    else next.add(id);
  }
  return { ...selection, ids: next };
}

function format(date: string, options: Intl.DateTimeFormatOptions): string {
  // Dates are calendar days; reading them as UTC keeps them from shifting.
  return new Intl.DateTimeFormat("en-US", { ...options, timeZone: "UTC" }).format(
    new Date(`${date}T00:00:00Z`),
  );
}

/** "Thursday, May 1, 2025"; other labels, such as "No date", pass through. */
export function friendlyDay(label: string): string {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(label)) return label;
  return format(label, { weekday: "long", month: "long", day: "numeric", year: "numeric" });
}

/** "May 1, 2025", or "Jun 13 – 15, 2025" for several days. */
export function friendlyRange(photos: Photo[]): string {
  const range = dateRange(photos);
  if (range === "No date") return range;
  const [first, last = first] = range.split(" to ") as [string, string?];
  const full = { month: "short", day: "numeric", year: "numeric" } as const;
  if (first === last) return format(first, full);
  if (first.slice(0, 4) !== last.slice(0, 4)) {
    return `${format(first, full)} – ${format(last, full)}`;
  }
  const end =
    first.slice(0, 7) === last.slice(0, 7)
      ? format(last, { day: "numeric" })
      : format(last, { month: "short", day: "numeric" });
  return `${format(first, { month: "short", day: "numeric" })} – ${end}, ${first.slice(0, 4)}`;
}

export type Filter = "all" | "review" | "ready";

export function matchesFilter(group: Group, filter: Filter): boolean {
  if (filter === "all") return true;
  return !isTray(group) && group.ready === (filter === "ready");
}

/** The next group not yet ready after `current`, wrapping round to the start. */
export function nextToReview(groups: Group[], current: number): Group | undefined {
  const at = groups.findIndex((g) => g.id === current);
  return [...groups.slice(at + 1), ...groups.slice(0, at)].find((g) => !isTray(g) && !g.ready);
}

export interface Place {
  lat: number;
  lon: number;
}

/** Typed coordinates, or `null` if they are not a place on the map. */
export function parsePlace(lat: string, lon: string): Place | null {
  const read = (text: string, limit: number) => {
    const n = text.trim() === "" ? NaN : Number(text);
    return Math.abs(n) <= limit ? n : null;
  };
  const [a, b] = [read(lat, 90), read(lon, 180)];
  return a === null || b === null ? null : { lat: a, lon: b };
}

/** Every copy but the first of each set. */
export const extraCopies = (sets: { id: number }[][]) =>
  sets.flatMap((set) => set.slice(1).map((c) => c.id));

/** Whether deleting `chosen` leaves at least one file of every set. */
export const keepsOneOfEach = (sets: { id: number }[][], chosen: ReadonlySet<number>) =>
  sets.every((set) => set.some((c) => !chosen.has(c.id)));

const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? "" : "s"}`;

/** "12 photos", "3 videos", or "12 photos, 3 videos". */
export function mediaLabel(total: number, videos: number): string {
  if (videos === 0) return count(total);
  if (videos === total) return plural(videos, "video");
  return `${count(total - videos)}, ${plural(videos, "video")}`;
}

export const mediaCount = (photos: Photo[]) =>
  mediaLabel(photos.length, photos.filter((p) => p.video).length);
