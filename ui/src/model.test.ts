import { describe, expect, it } from "vitest";
import type { Group, Photo } from "./api";
import {
  extraCopies,
  keepsOneOfEach,
  parsePlace,
  dateRange,
  friendlyDay,
  friendlyRange,
  mediaLabel,
  nextToReview,
  noSelection,
  representatives,
  rows,
  select,
  toggleAll,
} from "./model";

const photo = (id: number, date: string | null): Photo => ({
  id,
  date,
  name: `${id}.jpg`,
  time: null,
  excluded: false,
  onlineOnly: false,
  located: false,
  video: false,
});

describe("grid rows", () => {
  it("starts a new row for each day and when a row is full", () => {
    const photos = [1, 2, 3].map((i) => photo(i, "2025-01-01")).concat(photo(4, "2025-01-02"));
    const shape = rows(photos, 2).map((r) => (r.kind === "day" ? r.label : r.photos.length));
    expect(shape).toEqual(["2025-01-01", 2, 1, "2025-01-02", 1]);
  });
});

describe("selection", () => {
  const order = [5, 3, 8, 1];
  it("selects ranges in display order", () => {
    const first = select(noSelection, order, 3, "replace");
    expect([...select(first, order, 1, "range").ids]).toEqual([3, 8, 1]);
    expect([...select(first, order, 5, "range").ids]).toEqual([5, 3]);
  });
  it("selects and deselects a whole day, keeping the rest", () => {
    const one = select(noSelection, order, 5, "replace");
    const day = toggleAll(one, [3, 8]);
    expect([...day.ids]).toEqual([5, 3, 8]);
    expect([...toggleAll(day, [3, 8]).ids]).toEqual([5]);
  });
  it("toggles", () => {
    const one = select(noSelection, order, 8, "toggle");
    expect(select(one, order, 8, "toggle").ids.size).toBe(0);
  });
});

describe("summaries", () => {
  it("formats date ranges and picks spread thumbnails", () => {
    expect(dateRange([photo(1, null)])).toBe("No date");
    expect(dateRange([photo(1, "2025-01-02"), photo(2, "2025-01-01")])).toBe(
      "2025-01-01 to 2025-01-02",
    );
    const many = Array.from({ length: 10 }, (_, i) => photo(i, null));
    expect(representatives(many).map((p) => p.id)).toEqual([0, 3, 6, 9]);
  });
});

describe("review workflow", () => {
  it("counts photos and videos", () => {
    expect(mediaLabel(1, 0)).toBe("1 photo");
    expect(mediaLabel(2, 2)).toBe("2 videos");
    expect(mediaLabel(5, 1)).toBe("4 photos, 1 video");
  });
  it("writes dates the way people read them", () => {
    const range = (a: string, b: string) => friendlyRange([photo(1, a), photo(2, b)]);
    expect(range("2025-05-01", "2025-05-01")).toBe("May 1, 2025");
    expect(range("2025-06-13", "2025-06-15")).toBe("Jun 13 – 15, 2025");
    expect(range("2025-06-30", "2025-07-02")).toBe("Jun 30 – Jul 2, 2025");
    expect(range("2025-12-30", "2026-01-02")).toBe("Dec 30, 2025 – Jan 2, 2026");
    expect(friendlyDay("2025-05-01")).toBe("Thursday, May 1, 2025");
    expect(friendlyDay("No date")).toBe("No date");
  });
  it("goes to the next group that is not ready, skipping trays", () => {
    const group = (id: number, ready: boolean, kind: Group["kind"] = "Suggested") =>
      ({ id, ready, kind }) as Group;
    const groups = [group(1, false), group(2, false), group(3, true), group(4, false, "Loose")];
    expect(nextToReview(groups, 2)?.id).toBe(1);
    expect(nextToReview(groups, 1)?.id).toBe(2);
    expect(nextToReview([group(1, false), group(3, true)], 1)).toBeUndefined();
  });
});

it("duplicates keep the first copy and never all of a set", () => {
  const sets = [[{ id: 1 }, { id: 2 }], [{ id: 3 }, { id: 4 }, { id: 5 }]];
  expect(extraCopies(sets)).toEqual([2, 4, 5]);
  expect(keepsOneOfEach(sets, new Set([2, 4, 5]))).toBe(true);
  expect(keepsOneOfEach(sets, new Set([1, 2]))).toBe(false);
});

it("accepts typed coordinates only if they are on the map", () => {
  expect(parsePlace(" 18.4 ", "-66.05")).toEqual({ lat: 18.4, lon: -66.05 });
  expect(parsePlace("-90", "180")).toEqual({ lat: -90, lon: 180 });
  for (const [lat, lon] of [["", "0"], ["0", " "], ["91", "0"], ["0", "-181"], ["18,4", "0"], ["x", "0"]]) {
    expect(parsePlace(lat!, lon!)).toBeNull();
  }
});
