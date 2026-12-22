import { createRoot } from "react-dom/client";
import { App } from "./App";
import "./styles/tokens.css";
import "./styles/base.css";
import "./styles/controls.css";
import "./styles/shell.css";
import "./styles/cut.css";
import "./styles/join.css";
import "./styles/convert.css";
import "./styles/record.css";

createRoot(document.getElementById("root")!).render(<App />);
