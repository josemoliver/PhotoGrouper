import { useState } from "react";

/** Shows a placeholder when Windows has no thumbnail for the file. */
export function Thumbnail({ src }: { src: string }) {
  const [failed, setFailed] = useState<string | null>(null);
  if (failed === src) return <span className="placeholder">No preview</span>;
  return <img src={src} alt="" loading="lazy" draggable={false} onError={() => setFailed(src)} />;
}
