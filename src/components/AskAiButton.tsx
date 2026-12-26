import React, { useEffect, useState } from "react";
import { Check, MessageCircleQuestion } from "lucide-react";
import { useI18n } from "../i18n";
import { fillQuestion, hideUser } from "../lib/askAi";
import { IconButton } from "./ui";

/** Chép sẵn câu hỏi để người dùng dán vào AI của họ. SysSweep không tự gửi gì ra ngoài. */
export const AskAiButton: React.FC<{ path: string; size: string }> = ({ path, size }) => {
  const { t } = useI18n();
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(false), 2500);
    return () => clearTimeout(timer);
  }, [copied]);

  const copy = () =>
    navigator.clipboard
      .writeText(fillQuestion(t("ask.question"), { path: hideUser(path), size }))
      .then(() => setCopied(true), () => setCopied(false));

  return (
    <IconButton label={t(copied ? "ask.copied" : "ask.copy")} onClick={() => void copy()}>
      {copied ? <Check className="w-4 h-4 text-emerald-600" /> : <MessageCircleQuestion className="w-4 h-4" />}
    </IconButton>
  );
};
