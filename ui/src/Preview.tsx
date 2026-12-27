import { Button } from "@fluentui/react-components";
import { useState } from "react";
import { api, imageUrl, type Photo } from "./api";

/** One photo or video, full window. */
export function Preview(props: {
  photo: Photo | undefined;
  generation: number;
  id: number;
  onClose: () => void;
  onError: (message: string) => void;
}) {
  const { photo, generation, id } = props;
  const [unplayable, setUnplayable] = useState(false);
  const openOutside = () =>
    api.openVideo(generation, id).catch((e: unknown) => {
      props.onClose();
      props.onError(String(e));
    });
  return (
    <div
      className="preview"
      role="dialog"
      aria-modal="true"
      aria-label={photo?.video ? "Video preview" : "Photo preview"}
      onClick={props.onClose}
    >
      {!photo?.video ? (
        <img src={imageUrl("full", generation, id)} alt={photo?.name} />
      ) : unplayable ? (
        <p role="alert">
          {photo.onlineOnly
            ? "This video is online only. Download it to play it."
            : "This video cannot be played here. Try your video player."}
        </p>
      ) : (
        <video
          src={imageUrl("video", generation, id)}
          aria-label={photo.name}
          controls
          autoPlay
          onClick={(e) => e.stopPropagation()}
          onError={() => setUnplayable(true)}
          // A codec Windows lacks can leave the sound playing with no picture.
          onLoadedMetadata={(e) => e.currentTarget.videoWidth === 0 && setUnplayable(true)}
        />
      )}
      <div className="preview-actions" onClick={(e) => e.stopPropagation()}>
        {photo?.video && <Button onClick={() => void openOutside()}>Open in player</Button>}
        <Button autoFocus onClick={props.onClose}>
          Close (Esc)
        </Button>
      </div>
    </div>
  );
}
