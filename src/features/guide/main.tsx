import "@fontsource-variable/inter";
import "./guide.css";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { GuideApp } from "./GuideApp";

/** Entry of NOVA's guide overlay (guide.html). No Tailwind: plain CSS keeps the layer light. */
const container = document.getElementById("root");
if (!container) throw new Error("NOVA guide: #root element is missing from guide.html");
createRoot(container).render(
  <StrictMode>
    <GuideApp />
  </StrictMode>,
);
