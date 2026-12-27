import { useDroppable } from "@dnd-kit/core";
import { Badge, Button, ProgressBar, Slider, Tab, TabList } from "@fluentui/react-components";
import {
  CheckmarkCircleFilled,
  CheckmarkCircleRegular,
  MergeRegular,
} from "@fluentui/react-icons";
import { useVirtualizer } from "@tanstack/react-virtual";
import { memo, useEffect, useRef, useState } from "react";
import { imageUrl, type Group } from "./api";
import { friendlyRange, isTray, matchesFilter, mediaCount, representatives, title, type Filter } from "./model";
import { Thumbnail } from "./Thumbnail";

const CARD_HEIGHT = 92;
const HEADING_HEIGHT = 30;

const Card = memo(function Card(props: {
  group: Group;
  generation: number;
  current: boolean;
  marked: boolean;
  onPick: (id: number, additive: boolean) => void;
  onReady: (id: number, ready: boolean) => void;
  onMenu: (id: number, x: number, y: number) => void;
}) {
  const { group, generation, current, marked, onPick } = props;
  const tray = isTray(group);
  const { setNodeRef, isOver } = useDroppable({ id: group.id, disabled: tray });
  const summary = `${friendlyRange(group.photos)} · ${mediaCount(group.photos)}`;
  const check = !tray && !group.locked && group.confidence !== "High";
  const cover = representatives(group.photos);
  return (
    <div
      ref={setNodeRef}
      className={["card", current && "current", marked && "marked", isOver && "over"]
        .filter(Boolean)
        .join(" ")}
    >
      <button
        className="card-open"
        aria-pressed={current || marked}
        aria-label={[
          title(group),
          summary,
          check && `${group.confidence} confidence`,
          group.locked && !tray && "edited",
          group.ready && "ready to move",
        ]
          .filter(Boolean)
          .join(", ")}
        onClick={(e) => onPick(group.id, e.ctrlKey)}
        onContextMenu={(e) => {
          e.preventDefault();
          props.onMenu(group.id, e.clientX, e.clientY);
        }}
        data-group={group.id}
      >
        <span className={cover.length < 4 ? "cover single" : "cover"}>
          {(cover.length < 4 ? cover.slice(0, 1) : cover).map((p) => (
            <Thumbnail key={p.id} src={imageUrl("thumb", generation, p.id)} />
          ))}
        </span>
        <span className="card-text">
          <span className="card-title">{title(group)}</span>
          <span className="card-detail">{summary}</span>
          <span className="card-badges">
            {group.ready && (
              <Badge appearance="tint" color="success">
                Ready
              </Badge>
            )}
            {check && (
              <Badge appearance="tint" color="warning">
                Worth a check
              </Badge>
            )}
          </span>
        </span>
      </button>
      {!tray && (
        <Button
          className="card-ready"
          appearance="transparent"
          size="small"
          aria-pressed={group.ready}
          aria-label={`${group.ready ? "Unmark" : "Mark"} ${title(group)} as ready to move`}
          title={group.ready ? "Ready to move" : "Mark as ready to move"}
          icon={group.ready ? <CheckmarkCircleFilled /> : <CheckmarkCircleRegular />}
          onClick={() => props.onReady(group.id, !group.ready)}
        />
      )}
    </div>
  );
});

type Item = { heading: string } | { group: Group };

export function Sidebar(props: {
  groups: Group[];
  generation: number;
  sensitivity: number;
  current: number | null;
  marked: ReadonlySet<number>;
  onPick: (id: number, additive: boolean) => void;
  onReady: (id: number, ready: boolean) => void;
  onSensitivity: (step: number) => void;
  onMerge: () => void;
  onMenu: (id: number, x: number, y: number) => void;
  onClearMarked: () => void;
  mergeCount: number;
}) {
  const [filter, setFilter] = useState<Filter>("all");
  const scroller = useRef<HTMLDivElement>(null);

  const real = props.groups.filter((g) => !isTray(g));
  const ready = real.filter((g) => g.ready).length;
  const shown = props.groups.filter((g) => matchesFilter(g, filter));
  const items: Item[] = shown.flatMap((group, i) =>
    isTray(group) && (i === 0 || !isTray(shown[i - 1]!))
      ? [{ heading: "Set aside" }, { group }]
      : [{ group }],
  );

  const list = useVirtualizer({
    count: items.length,
    getScrollElement: () => scroller.current,
    getItemKey: (i) => {
      const item = items[i]!;
      return "group" in item ? item.group.id : item.heading;
    },
    estimateSize: (i) => ("group" in items[i]! ? CARD_HEIGHT : HEADING_HEIGHT),
    overscan: 4,
  });
  useEffect(() => list.measure(), [filter, items.length, list]);

  const currentIndex = items.findIndex((i) => "group" in i && i.group.id === props.current);
  useEffect(() => {
    if (currentIndex >= 0) list.scrollToIndex(currentIndex);
  }, [currentIndex, list]);

  return (
    <nav className="sidebar" aria-label="Groups">
      <div className="sidebar-head">
        <div className="progress-line">
          <strong>Review progress</strong>
          <span>
            {ready} of {real.length} ready
          </span>
        </div>
        <ProgressBar
          value={real.length ? ready / real.length : 0}
          color="success"
          aria-label="Groups marked ready"
        />
        <TabList
          size="small"
          selectedValue={filter}
          onTabSelect={(_, d) => setFilter(d.value as Filter)}
        >
          <Tab value="all">All</Tab>
          <Tab value="review">To review ({real.length - ready})</Tab>
          <Tab value="ready">Ready ({ready})</Tab>
        </TabList>
        <label className="sensitivity">
          <span>Fewer groups</span>
          <Slider
            size="small"
            min={1}
            max={5}
            step={1}
            value={props.sensitivity}
            aria-label="Grouping sensitivity"
            onChange={(_, d) => props.onSensitivity(d.value)}
          />
          <span>More</span>
        </label>
      </div>

      <div className="cards" ref={scroller}>
        {items.length === 0 && (
          <p className="empty">
            {filter === "ready" ? "No groups are marked ready yet." : "Every group is ready."}
          </p>
        )}
        <div style={{ height: list.getTotalSize(), position: "relative" }}>
          {list.getVirtualItems().map((row) => {
            const item = items[row.index]!;
            return (
              <div
                key={row.key}
                className="virtual"
                style={{ height: row.size, transform: `translateY(${row.start}px)` }}
              >
                {"group" in item ? (
                  <Card
                    group={item.group}
                    generation={props.generation}
                    current={item.group.id === props.current}
                    marked={props.marked.has(item.group.id)}
                    onPick={props.onPick}
                    onReady={props.onReady}
                    onMenu={props.onMenu}
                  />
                ) : (
                  <h3 className="set-aside">{item.heading}</h3>
                )}
              </div>
            );
          })}
        </div>
      </div>

      <div className="sidebar-foot">
        {props.mergeCount > 1 ? (
          <>
            <Button appearance="primary" icon={<MergeRegular />} onClick={props.onMerge}>
              Merge {props.mergeCount} groups
            </Button>
            <Button appearance="subtle" onClick={props.onClearMarked}>
              Cancel
            </Button>
          </>
        ) : (
          <span className="hint">
            Ctrl+click groups to merge them.
            <br />
            Place names © GeoNames, CC BY 4.0
          </span>
        )}
      </div>
    </nav>
  );
}
