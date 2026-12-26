import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { AppProviders } from "./i18n";
import { setBackendLanguage } from "./lib/api";
import { getLang } from "./lib/lang";
import "./index.css";

// Menu chuột phải và phím tải lại của trình duyệt không có nghĩa trong một phần mềm
window.addEventListener("contextmenu", (e) => {
  const editable = e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement;
  if (!editable && !window.getSelection()?.toString()) e.preventDefault();
});
window.addEventListener("keydown", (e) => {
  if (e.key === "F5" || (e.ctrlKey && /^[rp]$/i.test(e.key))) e.preventDefault();
});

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
