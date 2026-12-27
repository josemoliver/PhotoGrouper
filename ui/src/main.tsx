import { FluentProvider, webDarkTheme, webLightTheme } from "@fluentui/react-components";
import { StrictMode, useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import "./styles.css";

function Root() {
  const query = window.matchMedia("(prefers-color-scheme: dark)");
  const [dark, setDark] = useState(query.matches);
  useEffect(() => {
    const listener = (e: MediaQueryListEvent) => setDark(e.matches);
    query.addEventListener("change", listener);
    return () => query.removeEventListener("change", listener);
  }, [query]);
  return (
    <FluentProvider theme={dark ? webDarkTheme : webLightTheme} className="provider">
      <App />
    </FluentProvider>
  );
}

// The web view's own menu (Back, Reload, Print) has no place in the app. Text
// fields keep it for cut, copy and paste.
document.addEventListener("contextmenu", (e) => {
  if (!(e.target as Element).closest("input, textarea")) e.preventDefault();
});

// Reloading would drop the open folder from view (F5 re-scans it instead, see
// App), and printing the window is not a feature.
window.addEventListener(
  "keydown",
  (e) => {
    const key = e.key.toLowerCase();
    if (key === "f5" || (e.ctrlKey && (key === "r" || key === "p"))) e.preventDefault();
  },
  { capture: true },
);

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <Root />
  </StrictMode>,
);
