import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "@fontsource/dm-sans/400.css";
import "@fontsource/dm-sans/500.css";
import "@fontsource/dm-sans/600.css";
import "@fontsource/manrope/700.css";
import "./styles/global.css";
import { App } from "./app/App";
import { createClient } from "./adapter";

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App client={createClient()} />
  </StrictMode>,
);
