import { LoaderCircle, Pause, Play, Send, Square } from "lucide-react";
import { useRef } from "react";

type Props = {
  running: boolean; stopping: boolean; resumable: boolean; canSend: boolean; disabled: boolean;
  labels: { send: string; pause: string; stopping: string; resume: string };
  hints?: Partial<Record<keyof Props["labels"], string>>;
  stopOnly?: boolean;
  checkingResume?: string;
  send: () => void; pause: () => void; resume: () => void;
};

export function ComposerAction(props: Props) {
  const { running, stopping, resumable, canSend, disabled, labels, hints, stopOnly, checkingResume, send, pause, resume } = props;
  const mode = stopping ? "stopping" : running ? "pause" : checkingResume ? "checking" : resumable ? "resume" : "send";
  const pointerAction = useRef<typeof mode | null>(null);
  const awaitingReceipt = mode === "stopping" || mode === "checking";
  const Icon = awaitingReceipt ? LoaderCircle : mode === "pause" ? (stopOnly ? Square : Pause) : mode === "resume" ? Play : Send;
  const label = mode === "checking" ? checkingResume : labels[mode];
  const hint = mode === "checking" ? undefined : hints?.[mode];
  const blocked = !running && (disabled || (mode === "send" && !canSend));
  return <button type="button" className="send-button composer-action" data-action={mode}
    title={hint ?? label} aria-label={label} aria-description={hint} aria-busy={awaitingReceipt || undefined}
    aria-disabled={awaitingReceipt || undefined} disabled={!awaitingReceipt && blocked}
    onKeyDown={event => {
      // One held Enter must not activate a different action before keyup.
      if (event.key === "Enter" && (event.repeat || event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229)) event.preventDefault();
    }}
    onClick={event => {
      // A new pointer or keyboard gesture starts with fresh intent, even when the button is busy.
      if (event.detail <= 1) pointerAction.current = event.detail === 1 ? mode : null;
      if (awaitingReceipt || blocked) return;
      // One pointer sequence must never activate a different action after a state change.
      if (event.detail > 1 && pointerAction.current && pointerAction.current !== mode) return;
      if (mode === "pause") pause();
      else if (mode === "resume") resume();
      else send();
    }}>
    <Icon size={17} aria-hidden="true" />
  </button>;
}
