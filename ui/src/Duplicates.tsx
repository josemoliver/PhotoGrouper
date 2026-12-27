import {
  Button,
  Checkbox,
  Dialog,
  DialogActions,
  DialogBody,
  DialogContent,
  DialogSurface,
  DialogTitle,
} from "@fluentui/react-components";
import { useState } from "react";
import { imageUrl, type Duplicates } from "./api";
import { extraCopies, keepsOneOfEach } from "./model";
import { Thumbnail } from "./Thumbnail";

/** More sets than this are reached by dealing with the first ones. */
const SHOWN = 100;

export function DuplicatesDialog(props: {
  found: Duplicates;
  generation: number;
  onDelete: (ids: number[]) => void;
  onClose: () => void;
}) {
  const sets = props.found.sets.slice(0, SHOWN);
  const [chosen, setChosen] = useState<ReadonlySet<number>>(() => new Set(extraCopies(sets)));
  const safe = keepsOneOfEach(sets, chosen);
  const toggle = (id: number) =>
    setChosen((old) => {
      const next = new Set(old);
      if (!next.delete(id)) next.add(id);
      return next;
    });
  const total = props.found.sets.length;
  return (
    <Dialog open onOpenChange={(_, d) => !d.open && props.onClose()}>
      <DialogSurface>
        <DialogBody>
          <DialogTitle>
            {total === 0 ? "No duplicates found" : `${total} set${total === 1 ? "" : "s"} of identical files`}
          </DialogTitle>
          <DialogContent className="organize">
            {total > 0 && <p>Ticked copies will be deleted. You confirm on the next screen.</p>}
            {total > SHOWN && <p>Showing the first {SHOWN}. Search again afterwards for the rest.</p>}
            {sets.map((set, i) => (
              <fieldset className="copies" key={set[0]!.id}>
                <legend>Set {i + 1}</legend>
                {set.map((copy) => (
                  <div className="copy" key={copy.id}>
                    <Thumbnail src={imageUrl("thumb", props.generation, copy.id)} />
                    <Checkbox
                      checked={chosen.has(copy.id)}
                      onChange={() => toggle(copy.id)}
                      label={
                        copy.companions > 0
                          ? `${copy.path} (+${copy.companions} linked file${copy.companions === 1 ? "" : "s"})`
                          : copy.path
                      }
                    />
                  </div>
                ))}
              </fieldset>
            ))}
            {!safe && <p role="alert">Leave at least one copy in every set unticked.</p>}
            {props.found.unchecked.length > 0 && (
              <details>
                <summary>{props.found.unchecked.length} files could not be compared</summary>
                <ul>
                  {props.found.unchecked.map(([file, why]) => (
                    <li key={file}>
                      {file}: {why}
                    </li>
                  ))}
                </ul>
              </details>
            )}
          </DialogContent>
          <DialogActions>
            {total > 0 && (
              <Button
                appearance="primary"
                disabled={!safe || chosen.size === 0}
                onClick={() => props.onDelete([...chosen])}
              >
                Delete {chosen.size} cop{chosen.size === 1 ? "y" : "ies"}…
              </Button>
            )}
            <Button onClick={props.onClose}>{total > 0 ? "Cancel" : "Close"}</Button>
          </DialogActions>
        </DialogBody>
      </DialogSurface>
    </Dialog>
  );
}
