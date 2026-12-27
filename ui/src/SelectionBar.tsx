import {
  Button,
  Menu,
  MenuItem,
  MenuList,
  MenuPopover,
  MenuTrigger,
  Toolbar,
  ToolbarDivider,
} from "@fluentui/react-components";
import {
  ArrowMoveRegular,
  DeleteRegular,
  DismissRegular,
  EyeOffRegular,
  EyeRegular,
  FolderAddRegular,
  ImageRegular,
  SplitVerticalRegular,
} from "@fluentui/react-icons";
import type { RefObject } from "react";
import type { Group } from "./api";
import { friendlyRange, mediaCount, title } from "./model";

/** Actions on the selected photos, shown only when there is a selection. */
export function SelectionBar(props: {
  selected: number;
  /** What is selected, in words. */
  label: string;
  excluded: boolean;
  canSplit: boolean;
  targets: Group[];
  moveButton: RefObject<HTMLButtonElement | null>;
  onPreview: () => void;
  onSplit: () => void;
  onNewGroup: () => void;
  onExclude: () => void;
  onMove: (to: number) => void;
  onDelete: () => void;
  onClear: () => void;
}) {
  return (
    <Toolbar className="selection-bar" aria-label="Actions for the selected photos">
      <strong role="status">{props.label} selected</strong>
      <ToolbarDivider />
      <Button
        appearance="subtle"
        icon={<ImageRegular />}
        disabled={props.selected !== 1}
        onClick={props.onPreview}
      >
        Preview
      </Button>
      <Menu>
        <MenuTrigger disableButtonEnhancement>
          <Button
            ref={props.moveButton}
            appearance="subtle"
            icon={<ArrowMoveRegular />}
            disabled={props.targets.length === 0}
          >
            Move to
          </Button>
        </MenuTrigger>
        <MenuPopover className="menu">
          <MenuList>
            {props.targets.map((g) => (
              <MenuItem key={g.id} onClick={() => props.onMove(g.id)}>
                {title(g)} ({friendlyRange(g.photos)}, {mediaCount(g.photos)})
              </MenuItem>
            ))}
          </MenuList>
        </MenuPopover>
      </Menu>
      <Button appearance="subtle" icon={<FolderAddRegular />} onClick={props.onNewGroup}>
        New group
      </Button>
      <Button
        appearance="subtle"
        icon={<SplitVerticalRegular />}
        disabled={!props.canSplit}
        title="Start a new group with this photo and those after it (S)"
        onClick={props.onSplit}
      >
        Split here
      </Button>
      <Button
        appearance="subtle"
        icon={props.excluded ? <EyeRegular /> : <EyeOffRegular />}
        onClick={props.onExclude}
      >
        {props.excluded ? "Include" : "Exclude"}
      </Button>
      <Button
        appearance="subtle"
        icon={<DeleteRegular />}
        title="Delete (Delete key)"
        onClick={props.onDelete}
      >
        Delete…
      </Button>
      <ToolbarDivider />
      <Button
        appearance="subtle"
        icon={<DismissRegular />}
        aria-label="Clear selection"
        title="Clear selection (Esc)"
        onClick={props.onClear}
      />
    </Toolbar>
  );
}
