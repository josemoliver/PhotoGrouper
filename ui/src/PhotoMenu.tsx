import { Menu, MenuDivider, MenuItem, MenuList, MenuPopover, MenuTrigger } from "@fluentui/react-components";
import type { Group } from "./api";
import { dateRange, mediaCount, title } from "./model";

/** The right-click menu for photos in the grid. */
export function PhotoMenu(props: {
  x: number;
  y: number;
  selected: number;
  excluded: boolean;
  canSplit: boolean;
  targets: Group[];
  onClose: () => void;
  onPreview: () => void;
  onSplit: () => void;
  onNewGroup: () => void;
  onExclude: () => void;
  onMove: (to: number) => void;
  onDelete: () => void;
}) {
  const then = (action: () => void) => () => {
    action();
    props.onClose();
  };
  const target = { getBoundingClientRect: () => new DOMRect(props.x, props.y, 0, 0) };
  return (
    <Menu
      open
      onOpenChange={(_, d) => !d.open && props.onClose()}
      positioning={{ target, position: "below", align: "start" }}
    >
      <MenuPopover>
        <MenuList>
          <MenuItem disabled={props.selected !== 1} onClick={then(props.onPreview)}>
            Preview
          </MenuItem>
          <MenuDivider />
          <MenuItem disabled={!props.canSplit} onClick={then(props.onSplit)}>
            Start new group here
          </MenuItem>
          <MenuItem onClick={then(props.onNewGroup)}>
            New group from {props.selected} selected
          </MenuItem>
          <Menu>
            <MenuTrigger disableButtonEnhancement>
              <MenuItem disabled={props.targets.length === 0}>Move to</MenuItem>
            </MenuTrigger>
            <MenuPopover className="menu">
              <MenuList>
                {props.targets.map((g) => (
                  <MenuItem key={g.id} onClick={then(() => props.onMove(g.id))}>
                    {title(g)} ({dateRange(g.photos)}, {mediaCount(g.photos)})
                  </MenuItem>
                ))}
              </MenuList>
            </MenuPopover>
          </Menu>
          <MenuDivider />
          <MenuItem onClick={then(props.onExclude)}>{props.excluded ? "Include" : "Exclude"}</MenuItem>
          <MenuDivider />
          <MenuItem onClick={then(props.onDelete)}>Delete…</MenuItem>
        </MenuList>
      </MenuPopover>
    </Menu>
  );
}

/** The right-click menu for groups in the sidebar, once two or more are selected. */
export function GroupMenu(props: {
  x: number;
  y: number;
  count: number;
  onClose: () => void;
  onMerge: () => void;
}) {
  const target = { getBoundingClientRect: () => new DOMRect(props.x, props.y, 0, 0) };
  return (
    <Menu
      open
      onOpenChange={(_, d) => !d.open && props.onClose()}
      positioning={{ target, position: "below", align: "start" }}
    >
      <MenuPopover>
        <MenuList>
          <MenuItem
            onClick={() => {
              props.onMerge();
              props.onClose();
            }}
          >
            Merge {props.count} groups
          </MenuItem>
        </MenuList>
      </MenuPopover>
    </Menu>
  );
}
