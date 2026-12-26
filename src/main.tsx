import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { AppProviders } from "./i18n";
import { setBackendLanguage } from "./lib/api";
import { getLang } from "./lib/lang";
import "./index.css";

// Phần Rust phải biết ngôn ngữ trước lệnh đầu tiên, vì nhiều câu do nó trả về
void setBackendLanguage(getLang())
  .catch(() => undefined)
  .then(() => {
    ReactDOM.createRoot(document.getElementById("root")!).render(
      <React.StrictMode>
        <AppProviders>
          <App />
        </AppProviders>
      </React.StrictMode>
    );
  });
