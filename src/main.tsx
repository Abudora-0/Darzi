import { createRoot } from "react-dom/client";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { App } from "./App";
import { RegionPicker } from "./screens/RegionPicker";
import "./styles/tokens.css";
import "./styles/base.css";
import "./styles/controls.css";
import "./styles/shell.css";
import "./styles/cut.css";
import "./styles/join.css";
import "./styles/convert.css";
import "./styles/record.css";
import "./styles/settings.css";

const isPicker = getCurrentWindow().label === "region";
document.documentElement.classList.toggle("clear", isPicker);
createRoot(document.getElementById("root")!).render(isPicker ? <RegionPicker /> : <App />);
