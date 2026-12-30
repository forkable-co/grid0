import React from "react";
import { createRoot } from "react-dom/client";
import { autoMountSupportWidget } from "@forkable-co/ui";
import { App } from "./App";
import { LocaleProvider } from "./i18n";
// Brand type system, bundled (self-hosted, no external request): IBM Plex Sans
// for UI text, IBM Plex Mono for labels/metadata, Archivo for the wordmark and
// display headings — the care0-family typography, shared with word0.
import "@fontsource/ibm-plex-sans/400.css";
import "@fontsource/ibm-plex-sans/500.css";
import "@fontsource/ibm-plex-sans/600.css";
import "@fontsource/ibm-plex-sans/700.css";
import "@fontsource/ibm-plex-mono/400.css";
import "@fontsource/ibm-plex-mono/500.css";
import "@fontsource/ibm-plex-mono/600.css";
import "@fontsource/archivo/700.css";
import "@fontsource/archivo/800.css";
import "@fontsource/archivo/900.css";
// Shared design kit, installed from npm (public, anonymous — no token/.npmrc):
// the @forkable-co/tokens CSS contract, then our brand.css overriding only its
// BRAND group, then the @forkable-co/ui component styles, then app.css last.
import "@forkable-co/tokens/tokens.css";
import "./brand.css";
import "@forkable-co/ui/ui.css";
import "./app.css";

// Suite monitor widget: if the deployment configured it (the server injects
// window.__TYPE0_WIDGET__ from env), load type0's help + telemetry widget. No-op
// otherwise, so a standalone grid0 is unaffected.
autoMountSupportWidget();

createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <LocaleProvider>
      <App />
    </LocaleProvider>
  </React.StrictMode>,
);
