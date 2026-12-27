import {
  Button,
  Checkbox,
  Dialog,
  DialogActions,
  DialogBody,
  DialogContent,
  DialogSurface,
  DialogTitle,
  ProgressBar,
} from "@fluentui/react-components";
import {
  CheckmarkCircleRegular,
  FolderArrowRightRegular,
  FolderOpenRegular,
  ImageMultipleRegular,
} from "@fluentui/react-icons";

const steps = [
  {
    icon: <ImageMultipleRegular />,
    title: "1. Open a folder",
    text: "Photos and videos are grouped by when and where they were taken.",
  },
  {
    icon: <CheckmarkCircleRegular />,
    title: "2. Review the groups",
    text: "Name them, move photos between them, and mark each one ready.",
  },
  {
    icon: <FolderArrowRightRegular />,
    title: "3. Move into folders",
    text: "Preview every change first. You can undo a move afterwards.",
  },
];

export function Welcome(props: {
  includeSubfolders: boolean;
  onIncludeSubfolders: (value: boolean) => void;
  onOpen: () => void;
  error: string | null;
}) {
  return (
    <main className="welcome">
      <h1>Sort your photos and videos into the moments they came from</h1>
      <p className="lead">Your photos stay on this computer. Nothing moves until you confirm.</p>
      <ol className="steps">
        {steps.map((s) => (
          <li key={s.title}>
            <span className="step-icon" aria-hidden="true">
              {s.icon}
            </span>
            <strong>{s.title}</strong>
            <span>{s.text}</span>
          </li>
        ))}
      </ol>
      <Button appearance="primary" size="large" icon={<FolderOpenRegular />} onClick={props.onOpen}>
        Open folder…
      </Button>
      <Checkbox
        label="Include subfolders"
        checked={props.includeSubfolders}
        onChange={(_, d) => props.onIncludeSubfolders(d.checked === true)}
      />
      {props.error && <p role="alert">{props.error}</p>}
    </main>
  );
}

export function Working(props: {
  title: string;
  done: number;
  total: number;
  onCancel: () => void;
}) {
  return (
    <main className="welcome" aria-live="polite">
      <div className="working">
        <h2>{props.title}</h2>
        <ProgressBar value={props.total ? props.done / props.total : undefined} />
        <p>{props.total ? `${props.done} of ${props.total}` : "Listing files…"}</p>
        <Button onClick={props.onCancel}>Cancel</Button>
      </div>
    </main>
  );
}

/** Asks how to read the folder before the system picker, which cannot ask. */
export function OpenDialog(props: {
  includeSubfolders: boolean;
  onIncludeSubfolders: (value: boolean) => void;
  onOpen: () => void;
  onClose: () => void;
}) {
  return (
    <Dialog open onOpenChange={(_, d) => !d.open && props.onClose()}>
      <DialogSurface>
        <DialogBody>
          <DialogTitle>Open another folder</DialogTitle>
          <DialogContent>
            <Checkbox
              label="Include subfolders"
              checked={props.includeSubfolders}
              onChange={(_, d) => props.onIncludeSubfolders(d.checked === true)}
            />
          </DialogContent>
          <DialogActions>
            <Button appearance="primary" onClick={props.onOpen}>
              Choose folder…
            </Button>
            <Button onClick={props.onClose}>Cancel</Button>
          </DialogActions>
        </DialogBody>
      </DialogSurface>
    </Dialog>
  );
}
