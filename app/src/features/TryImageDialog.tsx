import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { Button, Dialog } from "../components/ui";
import { api } from "../lib/ipc";
import { prepareImage, readFile, type PreparedImage } from "../lib/image";

export const IMAGE_PROMPTS = [
  { id: "describe", label: "Describe the screen", prompt: "Describe what this screen shows and what the user is probably doing. Mention only what is visible." },
  { id: "read", label: "Read the text", prompt: "Write down the text you can read in this image, from top to bottom." },
  { id: "step", label: "Tutorial step", prompt: 'This is one frame of a screen recording. Write one tutorial step for it. Answer with JSON only: {"title": "...", "description": "..."}. Do not claim a click or typed text unless it is visible.' },
  { id: "zoom", label: "Zoom area", prompt: 'Choose the one area of this screenshot a viewer should look at. Answer with JSON only: {"x": 0, "y": 0, "width": 0, "height": 0, "rationale": "..."}. x and y are the top-left corner. All four numbers are fractions of the full image from 0 to 1.' },
];

interface Props {
  model: string;
  warning: ReactNode;
  /** Kept by the page, so the same screenshot can be tried on several models. */
  image: PreparedImage | null;
  onImage: (image: PreparedImage) => void;
  onClose: () => void;
  onRun: (prompt: string, image: PreparedImage) => void;
}

export function TryImageDialog({ model, warning, image, onImage, onClose, onRun }: Props) {
  const [prompt, setPrompt] = useState(IMAGE_PROMPTS[0]!.prompt);
  const [error, setError] = useState<string | null>(null);
  const picker = useRef<HTMLInputElement>(null);

  const load = useCallback(
    async (read: () => Promise<string | null>, missing: string) => {
      setError(null);
      try {
        const url = await read();
        if (url) onImage(await prepareImage(url));
        else setError(missing);
      } catch (e) {
        setError(e instanceof Error ? e.message : String(e));
      }
    },
    [onImage],
  );
  const paste = useCallback(() => load(api.clipboardImage, "There is no image on the clipboard. Copy a screenshot first."), [load]);

  useEffect(() => {
    const onPaste = (e: ClipboardEvent) => {
      // WebKitGTK reports a pasted image as an empty paste, so only text is left to the field.
      if (e.clipboardData?.types.includes("text/plain")) return;
      e.preventDefault();
      void paste();
    };
    document.addEventListener("paste", onPaste);
    return () => document.removeEventListener("paste", onPaste);
  }, [paste]);

  const run = () => {
    if (!image) return setError("Paste or choose an image first.");
    if (!prompt.trim()) return setError("Write a prompt.");
    onRun(prompt.trim(), image);
  };

  return (
    <Dialog
      open
      wide
      onClose={onClose}
      title={`Try ${model} with an image`}
      description="Paste a screenshot with Ctrl+V or choose a file. It goes only to Ollama on this computer and is not saved."
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" onClick={run}>{warning ? "Run anyway" : "Run"}</Button>
        </>
      }
    >
      {warning}
      <div className="image-drop">
        {image ? (
          <>
            <img src={image.url} alt="Image to send" />
            <span className="row-sub">
              {image.originalWidth} × {image.originalHeight}
              {image.width !== image.originalWidth && `, sent as ${image.width} × ${image.height}`}
            </span>
          </>
        ) : (
          <span className="row-sub">No image yet</span>
        )}
      </div>
      <div className="action-row">
        <Button size="sm" data-autofocus onClick={() => void paste()}>Paste image</Button>
        <Button size="sm" onClick={() => picker.current?.click()}>Choose file</Button>
        <input
          ref={picker}
          type="file"
          accept="image/png,image/jpeg,image/webp"
          aria-label="Image file"
          hidden
          onChange={(e) => {
            const file = e.target.files?.[0];
            e.target.value = ""; // choosing the same file again must still fire
            if (file) void load(() => readFile(file), "");
          }}
        />
      </div>
      {error && <p role="alert" className="field-error">{error}</p>}
      <div className="chips filter-chips" role="group" aria-label="Prompt ideas">
        {IMAGE_PROMPTS.map((p) => (
          <Button key={p.id} size="sm" variant={prompt === p.prompt ? "primary" : "default"} aria-pressed={prompt === p.prompt} onClick={() => setPrompt(p.prompt)}>{p.label}</Button>
        ))}
      </div>
      <label className="field">
        <span className="field-label">Prompt</span>
        <textarea rows={4} value={prompt} onChange={(e) => setPrompt(e.target.value)} />
      </label>
    </Dialog>
  );
}
