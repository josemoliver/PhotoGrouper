import {
  Button,
  Checkbox,
  Dialog,
  DialogActions,
  DialogBody,
  DialogContent,
  DialogSurface,
  DialogTitle,
  Select,
} from "@fluentui/react-components";
import type { Naming, Operation, Outcome, Plan } from "./api";
import { mediaLabel } from "./model";

const folders = (n: number) => `${n} folder${n === 1 ? "" : "s"}`;
const files = (n: number) => `${n} file${n === 1 ? "" : "s"}`;
const when = (seconds: number) => new Date(seconds * 1000).toLocaleString();

function Frame(props: {
  title: string;
  onClose: () => void;
  actions: React.ReactNode;
  children: React.ReactNode;
}) {
  return (
    <Dialog open onOpenChange={(_, d) => !d.open && props.onClose()}>
      {/* Taller than the window, the dialog scrolls inside itself, not off the screen. */}
      <DialogSurface className="organize-surface">
        <DialogBody className="organize-body">
          <DialogTitle>{props.title}</DialogTitle>
          <DialogContent className="organize">{props.children}</DialogContent>
          <DialogActions>{props.actions}</DialogActions>
        </DialogBody>
      </DialogSurface>
    </Dialog>
  );
}

function Pairs({ summary, items }: { summary: string; items: [string, string][] }) {
  if (items.length === 0) return null;
  return (
    <details open={items.length <= 5}>
      <summary>{summary}</summary>
      <ul>
        {items.map(([a, b]) => (
          <li key={`${a}\n${b}`}>
            {a}: {b}
          </li>
        ))}
      </ul>
    </details>
  );
}

export function PlanDialog(props: {
  plan: Plan;
  folder: string;
  naming: Naming;
  onNaming: (naming: Naming) => void;
  onChooseDestination: () => void;
  onUseOpenedFolder: () => void;
  onMove: () => void;
  onClose: () => void;
}) {
  const { plan, naming } = props;
  const nothing = plan.photos === 0;
  const what = mediaLabel(plan.photos, plan.videos);
  // A folder's own mix is not known here, so say "items" once videos are involved.
  const each = (n: number) =>
    plan.videos > 0 ? `${n} item${n === 1 ? "" : "s"}` : mediaLabel(n, 0);
  const where = plan.customDestination ? plan.destination : `${props.folder} (the opened folder)`;
  return (
    <Frame
      title="Preview: nothing has moved yet"
      onClose={props.onClose}
      actions={
        <>
          <Button appearance="primary" disabled={nothing} onClick={props.onMove}>
            Move {what}
          </Button>
          <Button onClick={props.onClose}>Cancel</Button>
        </>
      }
    >
      <div className="naming">
        <label>
          Folder layout{" "}
          <Select
            value={naming.layout}
            onChange={(_, d) =>
              props.onNaming({ ...naming, layout: d.value as Naming["layout"] })
            }
          >
            <option value="yearFolder">Year, then folder</option>
            <option value="folder">Folder only</option>
            <option value="yearMonthFolder">Year, month, then folder</option>
          </Select>
        </label>
        <Checkbox
          label="Prefix folders with date"
          checked={naming.datePrefix}
          onChange={(_, d) => props.onNaming({ ...naming, datePrefix: d.checked === true })}
        />
        {plan.dates?.severalDays && (
          <Select
            aria-label="Style for several days"
            disabled={!naming.datePrefix}
            value={naming.range}
            onChange={(_, d) => props.onNaming({ ...naming, range: d.value as Naming["range"] })}
          >
            <option value="short">{plan.dates.short}</option>
            <option value="full">{plan.dates.full}</option>
            <option value="startOnly">{plan.dates.startOnly} (first day only)</option>
          </Select>
        )}
        {naming.datePrefix && plan.dates && !plan.dates.severalDays && (
          <small>Each folder covers one day, so it gets that date.</small>
        )}
      </div>
      <div className="destination">
        <span>
          Save folders in: <strong>{where}</strong>
        </span>
        <Button size="small" onClick={props.onChooseDestination}>
          Change…
        </Button>
        {plan.customDestination && (
          <Button size="small" appearance="subtle" onClick={props.onUseOpenedFolder}>
            Use the opened folder
          </Button>
        )}
      </div>
      {plan.problem && <p role="alert">{plan.problem}</p>}
      {plan.copies && !nothing && (
        <p>
          This is another drive, so each photo is copied, checked against the original, and only
          then removed from here. It takes longer.
        </p>
      )}
      <p>
        {nothing
          ? "There is nothing to move."
          : `Move ${what}${
              plan.companions > 0
                ? ` and ${files(plan.companions)} that ${plan.companions === 1 ? "belongs" : "belong"} with them`
                : ""
            } into ${folders(plan.folders.length)}.`}
        {plan.renamed.length > 0 && ` ${files(plan.renamed.length)} will be renamed.`}
        {plan.blocked.length > 0 && ` ${files(plan.blocked.length)} will stay where they are.`}
      </p>
      <section className="folder-list" aria-label={`${folders(plan.folders.length)} to be created`}>
        <header>
          <span>{folders(plan.folders.length)}</span>
          {plan.folders.length > 3 && <small>scroll for more</small>}
        </header>
        {/* A fixed-height region: a long list scrolls here, not in the dialog. */}
        <ul tabIndex={0}>
          {plan.folders.map((f) => (
            <li key={f.path}>
              <span className="folder-path">{f.path}</span>
              <small>
                {each(f.photos)}
                {f.existing && " · already exists"}
              </small>
            </li>
          ))}
        </ul>
      </section>
      <Pairs summary="Renamed, because the name is taken" items={plan.renamed} />
      <Pairs summary="Staying where they are" items={plan.blocked} />
      {plan.warnings.map((w) => (
        <p key={w}>{w}</p>
      ))}
      {!nothing && (
        <p>
          You can undo this from History. It is still wise to have a backup, or to try it on a copy
          first.
        </p>
      )}
    </Frame>
  );
}

export function OutcomeDialog(props: {
  outcome: Outcome;
  /** What happened to the files. */
  verb?: string;
  onClose: () => void;
}) {
  const { outcome } = props;
  return (
    <Frame
      title={outcome.stopped ? "Stopped before finishing" : "Finished"}
      onClose={props.onClose}
      actions={<Button onClick={props.onClose}>Close</Button>}
    >
      <p role="status">
        {files(outcome.done)} {props.verb ?? "moved"}. {outcome.stopped}
      </p>
      <Pairs summary={`${files(outcome.problems.length)} left alone`} items={outcome.problems} />
    </Frame>
  );
}

export function HistoryDialog(props: {
  operations: Operation[];
  onUndo: (id: string) => void;
  onClose: () => void;
}) {
  return (
    <Frame
      title="History for this folder"
      onClose={props.onClose}
      actions={<Button onClick={props.onClose}>Close</Button>}
    >
      {props.operations.length === 0 && <p>Nothing has been moved yet.</p>}
      <ul>
        {props.operations.map((o) => (
          <li key={o.id}>
            {when(o.created)}: {o.moved} of {files(o.total)} in their new place{" "}
            <Button size="small" disabled={o.moved === 0} onClick={() => props.onUndo(o.id)}>
              Undo this move
            </Button>
          </li>
        ))}
      </ul>
      <p>Undo cannot reverse changes that other programs or a sync service made after the move.</p>
    </Frame>
  );
}

export function PendingBanner(props: {
  operation: Operation;
  onResume: () => void;
  onUndo: () => void;
  onDismiss: () => void;
}) {
  const { operation: o } = props;
  return (
    <div className="banner error" role="alert">
      A move from {when(o.created)} did not finish ({o.moved} of {files(o.total)} are in their new
      place).
      <Button appearance="primary" onClick={props.onResume}>
        Resume
      </Button>
      <Button onClick={props.onUndo}>Undo it</Button>
      <Button onClick={props.onDismiss}>Leave as is</Button>
    </div>
  );
}
