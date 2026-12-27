import {
  Button,
  Menu,
  MenuItem,
  MenuList,
  MenuPopover,
  MenuTrigger,
  Tooltip,
} from "@fluentui/react-components";
import {
  ArrowClockwiseRegular,
  ArrowRedoRegular,
  ArrowUndoRegular,
  ChevronDownRegular,
  CopyRegular,
  FolderArrowRightRegular,
  FolderOpenRegular,
  HistoryRegular,
} from "@fluentui/react-icons";
import type { View } from "./api";
import { mediaLabel } from "./model";

export function TopBar(props: {
  view: View;
  groupCount: number;
  readyCount: number;
  onOpen: () => void;
  onRescan: () => void;
  onUndo: () => void;
  onRedo: () => void;
  onHistory: () => void;
  onDuplicates: () => void;
  onMove: () => void;
}) {
  const { view, readyCount } = props;
  return (
    <header className="topbar">
      <Menu>
        <MenuTrigger disableButtonEnhancement>
          <Button
            appearance="subtle"
            className="folder-button"
            icon={<FolderOpenRegular />}
            aria-label={`Folder: ${view.folder}`}
          >
            <strong>{view.folder}</strong>
            <ChevronDownRegular />
          </Button>
        </MenuTrigger>
        <MenuPopover>
          <MenuList>
            <MenuItem onClick={props.onOpen}>Open another folder…</MenuItem>
          </MenuList>
        </MenuPopover>
      </Menu>
      <Tooltip content="Read the folder again (F5)" relationship="description">
        <Button appearance="subtle" icon={<ArrowClockwiseRegular />} onClick={props.onRescan}>
          Re-scan
        </Button>
      </Tooltip>
      <span className="summary">
        {mediaLabel(view.photoCount, view.videoCount)} · {props.groupCount} group{props.groupCount === 1 ? "" : "s"} ·{" "}
        {view.locatedCount} with a location
        {view.onlineOnlyCount > 0 && ` · ${view.onlineOnlyCount} online only (not read)`}
        {view.ignoredCount > 0 && ` · ${view.ignoredCount} other files left alone`}
      </span>
      <span className="spacer" />
      <Tooltip content="Undo (Ctrl+Z)" relationship="label">
        <Button
          appearance="subtle"
          icon={<ArrowUndoRegular />}
          disabled={!view.canUndo}
          onClick={props.onUndo}
        />
      </Tooltip>
      <Tooltip content="Redo (Ctrl+Y)" relationship="label">
        <Button
          appearance="subtle"
          icon={<ArrowRedoRegular />}
          disabled={!view.canRedo}
          onClick={props.onRedo}
        />
      </Tooltip>
      <Button appearance="subtle" icon={<CopyRegular />} onClick={props.onDuplicates}>
        Find duplicates
      </Button>
      <Button appearance="subtle" icon={<HistoryRegular />} onClick={props.onHistory}>
        History
      </Button>
      <Tooltip
        content={
          readyCount === 0 ? "Mark at least one group as ready" : "Preview before anything moves"
        }
        relationship="description"
      >
        <Button
          appearance="primary"
          icon={<FolderArrowRightRegular />}
          disabledFocusable={!!view.pending || readyCount === 0}
          onClick={props.onMove}
        >
          {readyCount === 0
            ? "Preview move…"
            : `Preview move of ${readyCount} group${readyCount === 1 ? "" : "s"}…`}
        </Button>
      </Tooltip>
    </header>
  );
}
