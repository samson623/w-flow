import { useCallback, useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { AppSnapshot, ProgressEvent } from "./types";

const emptySnapshot: AppSnapshot = {
  platform: "loading",
  workflow: "idle",
  activeJobId: null,
  permissions: { microphone: "unknown", accessibility: "unknown" },
  models: [],
  activeModel: "small.en",
  cleanupMode: "raw",
  hasApiKey: false,
  history: [],
  statusMessage: "Starting VoiceFlow…"
};

function formatBytes(bytes: number) {
  return `${(bytes / 1024 / 1024).toFixed(0)} MiB`;
}

function DictationHud() {
  const [stage, setStage] = useState("capturing");
  const [message, setMessage] = useState("Listening…");

  useEffect(() => {
    const unlisten = listen<ProgressEvent>("voiceflow://progress", (event) => {
      setStage(event.payload.stage);
      setMessage(event.payload.message);
    });
    return () => void unlisten.then((dispose) => dispose());
  }, []);

  const label = stage === "capturing"
    ? "Listening"
    : stage === "captured" || stage === "transcribing" || stage === "cleaning"
      ? "Transcribing"
      : stage === "inserting"
        ? "Inserting"
        : stage === "inserted"
          ? "Inserted"
          : stage === "error" || stage === "recoverable_failure"
            ? "Dictation failed"
            : "VoiceFlow";
  const detail = stage === "capturing"
    ? "Tap Right Option to stop"
    : message
        .replace(/^(platform|audio|transcription|workflow|model) error:\s*/i, "")
        .replace("no focused application was found", "Click inside a text field and try again")
        .replace(
          "local transcription contained only non-speech audio; the audio remains recoverable",
          "No speech was detected — try again closer to the microphone"
        );

  return (
    <div className={`dictation-hud hud-${stage}`} role="status" aria-live="polite">
      <div className="hud-indicator" aria-hidden="true">
        {[0, 1, 2, 3, 4].map((bar) => <span key={bar} />)}
      </div>
      <div className="hud-copy">
        <strong>{label}</strong>
        <span>{detail}</span>
      </div>
    </div>
  );
}

function SettingsApp() {
  const [snapshot, setSnapshot] = useState<AppSnapshot>(emptySnapshot);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [apiKey, setApiKey] = useState("");

  const refresh = useCallback(async () => {
    const next = await invoke<AppSnapshot>("get_app_snapshot");
    setSnapshot(next);
  }, []);

  useEffect(() => {
    void refresh().catch((reason: unknown) => setError(String(reason)));
    const unlisten = listen<ProgressEvent>("voiceflow://progress", (event) => {
      setSnapshot((current) => ({ ...current, statusMessage: event.payload.message }));
      if (event.payload.stage === "error") {
        setError(event.payload.message);
      }
      void refresh();
    });
    return () => void unlisten.then((dispose) => dispose());
  }, [refresh]);

  const activeModel = useMemo(
    () => snapshot.models.find((model) => model.id === snapshot.activeModel),
    [snapshot.activeModel, snapshot.models]
  );

  const run = async (action: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    try {
      await action();
      await refresh();
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(false);
    }
  };

  const toggleRecording = () =>
    run(() => invoke(snapshot.workflow === "capturing" ? "stop_dictation" : "start_dictation"));

  return (
    <main className="app-shell">
      <header className="hero">
        <div>
          <p className="eyebrow">PRIVATE, LOCAL DICTATION</p>
          <h1>VoiceFlow</h1>
          <p className="lede">Speak naturally. Keep the audio on your Mac. Put the words where your cursor is.</p>
        </div>
        <div className={`state-orb state-${snapshot.workflow}`} aria-label={`Workflow state: ${snapshot.workflow}`}>
          <span />
        </div>
      </header>

      <section className="dictation-card">
        <div className="status-line">
          <span className="status-dot" />
          {snapshot.statusMessage}
        </div>
        <button
          className={`record-button ${snapshot.workflow === "capturing" ? "recording" : ""}`}
          onClick={toggleRecording}
          disabled={busy || !activeModel?.installed || !["idle", "capturing", "recoverable_failure"].includes(snapshot.workflow)}
        >
          <span className="record-icon" />
          {snapshot.workflow === "capturing" ? "Stop and transcribe" : "Start dictation"}
        </button>
        <p className="shortcut-hint">
          Global shortcut: <kbd>{snapshot.platform === "macos" ? "Right ⌥" : "Ctrl Shift Space"}</kbd>
        </p>
        {!activeModel?.installed && <p className="callout">Install a local model below before recording.</p>}
      </section>

      {error && <div className="error-banner" role="alert">{error}</div>}

      <div className="dashboard-grid">
        <section className="panel">
          <div className="panel-heading">
            <div>
              <p className="section-kicker">ON DEVICE</p>
              <h2>Speech model</h2>
            </div>
            <span className="privacy-pill">Audio stays local</span>
          </div>
          <div className="model-list">
            {snapshot.models.map((model) => (
              <div className="model-row" key={model.id}>
                <div>
                  <strong>{model.label}</strong>
                  <span>{formatBytes(model.bytes)}{model.recommended ? " · Recommended" : ""}</span>
                </div>
                {model.installed ? (
                  <button className="quiet-button" onClick={() => run(() => invoke("set_active_model", { modelId: model.id }))}>
                    {snapshot.activeModel === model.id ? "Active" : "Use"}
                  </button>
                ) : (
                  <button className="quiet-button" disabled={busy} onClick={() => run(() => invoke("download_model", { modelId: model.id }))}>
                    Download
                  </button>
                )}
              </div>
            ))}
          </div>
        </section>

        <section className="panel">
          <div className="panel-heading">
            <div>
              <p className="section-kicker">ACCESS</p>
              <h2>Permissions</h2>
            </div>
          </div>
          <div className="permission-row"><span>Microphone</span><strong>{snapshot.permissions.microphone.replace("_", " ")}</strong></div>
          <div className="permission-row"><span>{snapshot.platform === "macos" ? "Accessibility" : "Text access"}</span><strong>{snapshot.permissions.accessibility.replace("_", " ")}</strong></div>
          <button className="secondary-button" onClick={() => run(() => invoke("request_permissions"))}>Check and request</button>
        </section>

        <section className="panel">
          <div className="panel-heading">
            <div>
              <p className="section-kicker">OPTIONAL</p>
              <h2>Text cleanup</h2>
            </div>
          </div>
          <label className="field-label" htmlFor="cleanup-mode">Mode</label>
          <select
            id="cleanup-mode"
            value={snapshot.cleanupMode}
            onChange={(event) => run(() => invoke("set_cleanup_mode", { mode: event.target.value }))}
          >
            <option value="raw">Raw — never sends text</option>
            <option value="polish">Polish</option>
            <option value="concise">Concise</option>
            <option value="professional">Professional</option>
          </select>
          <p className="fine-print">Cleanup sends transcript text—not audio—to OpenAI. Raw mode is fully offline.</p>
          <div className="api-key-row">
            <input
              type="password"
              value={apiKey}
              onChange={(event) => setApiKey(event.target.value)}
              placeholder={snapshot.hasApiKey ? "API key saved securely" : "OpenAI API key"}
              autoComplete="off"
            />
            <button
              className="quiet-button"
              disabled={!apiKey || busy}
              onClick={() => run(async () => {
                await invoke("save_api_key", { apiKey });
                setApiKey("");
              })}
            >Save</button>
          </div>
        </section>

        <section className="panel history-panel">
          <div className="panel-heading">
            <div>
              <p className="section-kicker">RECOVERABLE</p>
              <h2>Recent dictations</h2>
            </div>
          </div>
          {snapshot.history.length === 0 ? (
            <p className="empty-state">Your locally stored transcript history will appear here.</p>
          ) : (
            <div className="history-list">
              {snapshot.history.map((item) => (
                <article key={item.id} className="history-item">
                  <div><span>{item.state}</span><time>{new Date(item.createdAt).toLocaleString()}</time></div>
                  <p>{item.finalText || item.rawText || item.errorCode || "Recording captured"}</p>
                </article>
              ))}
            </div>
          )}
        </section>
      </div>
    </main>
  );
}

function App() {
  return getCurrentWindow().label === "hud" ? <DictationHud /> : <SettingsApp />;
}

export default App;
