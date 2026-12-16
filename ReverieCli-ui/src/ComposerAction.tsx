import { LoaderCircle, Pause, Play, Send } from "lucide-react";

type Props = {
  running: boolean; stopping: boolean; resumable: boolean; canSend: boolean; disabled: boolean;
  labels: { send: string; pause: string; stopping: string; resume: string };
  send: () => void; pause: () => void; resume: () => void;
};

export function ComposerAction(props: Props) {
  const { running, stopping, resumable, canSend, disabled, labels, send, pause, resume } = props;
  const mode = stopping ? "stopping" : running ? "pause" : resumable ? "resume" : "send";
  const Icon = mode === "stopping" ? LoaderCircle : mode === "pause" ? Pause : mode === "resume" ? Play : Send;
  const blocked = mode === "stopping" || (!running && (disabled || (mode === "send" && !canSend)));
  return <button type="button" className="send-button composer-action" data-action={mode}
    title={labels[mode]} aria-label={labels[mode]} aria-busy={mode === "stopping" || undefined}
    disabled={blocked} onClick={mode === "pause" ? pause : mode === "resume" ? resume : send}>
    <Icon size={17} aria-hidden="true" />
  </button>;
}
