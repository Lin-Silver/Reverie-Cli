import { createContext } from "react";
import type { MarkdownTerminalSelection } from "./markdown-command";

export const MarkdownTerminalSelectionContext = createContext<(MarkdownTerminalSelection & { onSelected?: () => void }) | null>(null);
