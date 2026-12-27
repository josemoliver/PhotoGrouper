import { Button } from "@fluentui/react-components";
import { useDraggable } from "@dnd-kit/core";
import { useVirtualizer } from "@tanstack/react-virtual";
import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { imageUrl, type Photo } from "./api";
import { friendlyDay, rows, type Selection } from "./model";
import { Thumbnail } from "./Thumbnail";

const GAP = 8;
const DAY_HEIGHT = 36;

type Mode = "replace" | "toggle" | "range";

const Tile = memo(function Tile(props: {
  photo: Photo;
  generation: number;
  selected: boolean;
  focused: boolean;
  size: number;
  onSelect: (id: number, mode: Mode) => void;
  onOpen: (id: number) => void;
  onMenu: (id: number, x: number, y: number) => void;
}) {
  const { photo, selected, focused } = props;
  const { setNodeRef, listeners } = useDraggable({ id: `photo-${photo.id}`, data: { photo: photo.id } });
  const ref = useRef<HTMLButtonElement | null>(null);
  useEffect(() => {
    if (focused && document.activeElement?.closest(".grid")) ref.current?.focus();
  }, [focused]);
  return (
    <button
      ref={(node) => {
        ref.current = node;
        setNodeRef(node);
      }}
      {...listeners}
      data-photo={photo.id}
      className={["tile", selected && "selected", photo.excluded && "excluded"].filter(Boolean).join(" ")}
      tabIndex={focused ? 0 : -1}
      style={{ width: props.size, height: props.size }}
      aria-pressed={selected}
      aria-label={[
        photo.name,
        photo.video && "video",
        photo.date,
        photo.time,
        photo.excluded && "excluded",
        photo.onlineOnly && "online only",
      ]
        .filter(Boolean)
        .join(", ")}
      title={`${photo.name}\n${photo.date ?? "No date"} ${photo.time ?? ""}`}
      onClick={(e) =>
        props.onSelect(photo.id, e.shiftKey ? "range" : e.ctrlKey ? "toggle" : "replace")
      }
      onDoubleClick={() => props.onOpen(photo.id)}
      onContextMenu={(e) => {
        e.preventDefault();
        // The menu key reports no pointer position, so open over the tile.
        const box = e.currentTarget.getBoundingClientRect();
        const keyboard = e.clientX === 0 && e.clientY === 0;
        props.onMenu(
          photo.id,
          keyboard ? box.left + box.width / 2 : e.clientX,
          keyboard ? box.top + box.height / 2 : e.clientY,
        );
      }}
    >
      <Thumbnail src={imageUrl("thumb", props.generation, photo.id)} />
      {photo.video && (
        <span className="play" aria-hidden="true">
          ▶
        </span>
      )}
      {photo.excluded && <span className="badge">Excluded</span>}
      {photo.onlineOnly && <span className="badge">Online only</span>}
    </button>
  );
});

export function Grid(props: {
  photos: Photo[];
  generation: number;
  size: number;
  selection: Selection;
  onSelect: (id: number, mode: Mode) => void;
  onOpen: (id: number) => void;
  onColumns: (columns: number) => void;
  onSelectDay: (ids: number[]) => void;
  onMenu: (id: number, x: number, y: number) => void;
}) {
  const { photos, selection, onColumns, size } = props;
  const cell = size + GAP;
  const scroller = useRef<HTMLDivElement>(null);
  const [columns, setColumns] = useState(4);

  useLayoutEffect(() => {
    const element = scroller.current!;
    const observer = new ResizeObserver(() => {
      const next = Math.max(1, Math.floor((element.clientWidth - 24) / cell));
      setColumns(next);
      onColumns(next);
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, [onColumns, cell]);

  const layout = useMemo(() => rows(photos, columns), [photos, columns]);
  const list = useVirtualizer({
    count: layout.length,
    getScrollElement: () => scroller.current,
    estimateSize: (i) => (layout[i]!.kind === "day" ? DAY_HEIGHT : cell),
    overscan: 3,
  });
  useEffect(() => list.measure(), [layout, cell, list]);

  const focus = selection.focus;
  useEffect(() => {
    const index = layout.findIndex((r) => r.kind === "photos" && r.photos.some((p) => p.id === focus));
    if (index >= 0) list.scrollToIndex(index);
  }, [focus, layout, list]);

  const tabStop = focus !== null && photos.some((p) => p.id === focus) ? focus : photos[0]?.id;

  return (
    <div className="grid" ref={scroller} role="group" aria-label="Photos in this group">
      <div style={{ height: list.getTotalSize(), position: "relative" }}>
        {list.getVirtualItems().map((item) => {
          const row = layout[item.index]!;
          return (
            <div
              key={item.key}
              className={row.kind === "day" ? "virtual row day" : "virtual row"}
              style={{ height: item.size, transform: `translateY(${item.start}px)` }}
            >
              {row.kind === "day" ? (
                <>
                  <h3>{friendlyDay(row.label)}</h3>
                  <Button
                    size="small"
                    appearance="subtle"
                    aria-label={`${row.ids.every((id) => selection.ids.has(id)) ? "Deselect" : "Select"} all from ${friendlyDay(row.label)}`}
                    onClick={() => props.onSelectDay(row.ids)}
                  >
                    {row.ids.every((id) => selection.ids.has(id)) ? "Deselect all" : "Select all"}
                  </Button>
                </>
              ) : (
                row.photos.map((photo) => (
                  <Tile
                    key={photo.id}
                    photo={photo}
                    size={size}
                    generation={props.generation}
                    selected={selection.ids.has(photo.id)}
                    focused={photo.id === tabStop}
                    onSelect={props.onSelect}
                    onOpen={props.onOpen}
                    onMenu={props.onMenu}
                  />
                ))
              )}
            </div>
          );
        })}
      </div>
    </div>
  );
}
