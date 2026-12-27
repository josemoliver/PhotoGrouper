import { Button, Input, MessageBar, MessageBarBody, Tooltip } from "@fluentui/react-components";
import {
  CheckmarkCircleFilled,
  CheckmarkRegular,
  FolderRegular,
  SelectAllOnRegular,
} from "@fluentui/react-icons";
import type { RefObject } from "react";
import type { Group } from "./api";
import { friendlyRange, isTray, mediaCount, title } from "./model";

const trayHelp = {
  Loose: "Single photos that did not belong to any occasion.",
  NeedsReview: "No reliable date, so these were not placed. Move them into a group.",
  NotCamera: "Downloads and received images. They are left where they are.",
  Screenshots: "Screenshots and screen recordings. They are left where they are.",
} as const;

export const SIZES = [
  { label: "S", name: "Small thumbnails", px: 110 },
  { label: "M", name: "Medium thumbnails", px: 160 },
  { label: "L", name: "Large thumbnails", px: 230 },
];

export function GroupHeader(props: {
  group: Group;
  nameInput: RefObject<HTMLInputElement | null>;
  size: number;
  onSize: (px: number) => void;
  onRename: (name: string) => void;
  onReady: (ready: boolean) => void;
  onReadyNext: () => void;
  onSelectAll: () => void;
}) {
  const { group } = props;
  const tray = isTray(group);
  return (
    <div className="group-head">
      <div className="group-title">
        {tray ? (
          <h2>{title(group)}</h2>
        ) : (
          <Input
            key={`${group.id}-${group.name}`}
            className="name"
            appearance="underline"
            size="large"
            aria-label="Group name"
            input={{ ref: props.nameInput }}
            defaultValue={group.name ?? ""}
            placeholder={group.suggested ?? "Untitled"}
            onBlur={(e) => {
              const name = e.target.value.trim();
              if (name !== (group.name ?? "")) props.onRename(name);
            }}
            onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()}
          />
        )}
        <span className="spacer" />
        {!tray &&
          (group.ready ? (
            <Button
              icon={<CheckmarkCircleFilled className="ready-icon" />}
              aria-pressed="true"
              onClick={() => props.onReady(false)}
              title="Choose to take this group out of the next move"
            >
              Ready to move
            </Button>
          ) : (
            <Tooltip content="Shortcut: R" relationship="description">
              <Button appearance="primary" icon={<CheckmarkRegular />} onClick={props.onReadyNext}>
                Ready &amp; next
              </Button>
            </Tooltip>
          ))}
      </div>
      <div className="group-meta">
        <span>{friendlyRange(group.photos)}</span>
        <span>{mediaCount(group.photos)}</span>
        {group.folder && (
          <span className="folder-path" title="The folder these photos will be moved into">
            <FolderRegular aria-hidden="true" /> {group.folder.replaceAll("/", " › ")}
          </span>
        )}
        <span className="spacer" />
        <Button
          appearance="subtle"
          size="small"
          icon={<SelectAllOnRegular />}
          onClick={props.onSelectAll}
        >
          Select all
        </Button>
        <span className="sizes" role="group" aria-label="Thumbnail size">
          {SIZES.map((s) => (
            <Button
              key={s.px}
              size="small"
              appearance={props.size === s.px ? "primary" : "subtle"}
              aria-pressed={props.size === s.px}
              aria-label={s.name}
              onClick={() => props.onSize(s.px)}
            >
              {s.label}
            </Button>
          ))}
        </span>
      </div>
      {tray && <p className="hint">{trayHelp[group.kind as keyof typeof trayHelp]}</p>}
      {!tray && !group.locked && group.reasons.length > 0 && (
        <MessageBar intent={group.confidence === "High" ? "info" : "warning"}>
          <MessageBarBody>{group.reasons.join(". ")}.</MessageBarBody>
        </MessageBar>
      )}
    </div>
  );
}
