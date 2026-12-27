import {
  Button,
  Checkbox,
  Dialog,
  DialogActions,
  DialogBody,
  DialogContent,
  DialogSurface,
  DialogTitle,
  Radio,
  RadioGroup,
} from "@fluentui/react-components";
import { useState } from "react";
import type { DeletePreview } from "./api";
import { mediaLabel } from "./model";

export function DeleteDialog(props: {
  preview: DeletePreview;
  /** Start on permanent deletion, as Shift+Delete does. */
  permanent: boolean;
  onDelete: (permanent: boolean) => void;
  onClose: () => void;
}) {
  const { preview } = props;
  const [permanent, setPermanent] = useState(props.permanent);
  const [understood, setUnderstood] = useState(false);
  const nothing = preview.files.length === 0;
  const what = mediaLabel(preview.photos, preview.videos);
  const others = preview.files.length - preview.photos;
  return (
    <Dialog open onOpenChange={(_, d) => !d.open && props.onClose()}>
      <DialogSurface>
        <DialogBody>
          <DialogTitle>{nothing ? "Nothing can be deleted" : `Delete ${what}?`}</DialogTitle>
          <DialogContent className="organize">
            {!nothing && (
              <>
                <RadioGroup
                  aria-label="How to delete"
                  value={permanent ? "permanent" : "bin"}
                  onChange={(_, d) => {
                    setPermanent(d.value === "permanent");
                    setUnderstood(false);
                  }}
                >
                  <Radio value="bin" label="Move to the Recycle Bin (you can restore them)" />
                  <Radio value="permanent" label="Delete permanently" />
                </RadioGroup>
                {permanent && (
                  <div role="alert">
                    Permanently deleted files cannot be recovered, by this app or from the Recycle
                    Bin.
                    <br />
                    <Checkbox
                      label="I understand these files cannot be recovered"
                      checked={understood}
                      onChange={(_, d) => setUnderstood(d.checked === true)}
                    />
                  </div>
                )}
                {preview.syncedBy && (
                  <p>
                    This folder is synced with {preview.syncedBy}, so they are also removed from your
                    other devices.
                  </p>
                )}
                <details open={preview.files.length <= 8}>
                  <summary>
                    {preview.files.length} file{preview.files.length === 1 ? "" : "s"}
                    {others > 0 && `, including ${others} that belong${others === 1 ? "s" : ""} with them`}
                  </summary>
                  <ul>
                    {preview.files.map((f) => (
                      <li key={f}>{f}</li>
                    ))}
                  </ul>
                </details>
              </>
            )}
            {preview.blocked.length > 0 && (
              <details open>
                <summary>Cannot be deleted here</summary>
                <ul>
                  {preview.blocked.map(([file, why]) => (
                    <li key={file}>
                      {file}: {why}
                    </li>
                  ))}
                </ul>
              </details>
            )}
            {preview.kept.length > 0 && (
              <p>Kept, because a photo that stays has the same name: {preview.kept.join(", ")}</p>
            )}
          </DialogContent>
          <DialogActions>
            <Button
              appearance="primary"
              className={permanent ? "danger" : undefined}
              disabled={nothing || (permanent && !understood)}
              onClick={() => props.onDelete(permanent)}
            >
              {permanent ? "Delete permanently" : "Move to Recycle Bin"}
            </Button>
            <Button onClick={props.onClose}>Cancel</Button>
          </DialogActions>
        </DialogBody>
      </DialogSurface>
    </Dialog>
  );
}
