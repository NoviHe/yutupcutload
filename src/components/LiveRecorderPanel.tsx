import { useEffect, useState } from "react";
import {
  AlertTriangle,
  BookmarkPlus,
  Flame,
  FolderOpen,
  Loader2,
  MessageSquare,
  Radio,
  Scissors,
  Square,
  Video,
} from "lucide-react";
import {
  addLiveBookmark,
  cutLocalClip,
  getLiveSession,
  onLiveChat,
  onLiveSpike,
  onLiveStatus,
  pickFilePath,
  revealFile,
  startLiveRecording,
  stopLiveRecording,
} from "../lib/tauriApi";
import { formatTime, parseTime } from "../lib/time";
import type {
  LiveChatMessageEvent,
  LiveSessionState,
  LiveSpikeEvent,
  LocalCutResult,
} from "../types/clip";

interface LiveRecorderPanelProps {
  streamUrl: string;
  onStreamUrlChange: (val: string) => void;
  onRecordingStatusChange: (isRecording: boolean) => void;
}

export function LiveRecorderPanel({
  streamUrl,
  onStreamUrlChange,
  onRecordingStatusChange,
}: LiveRecorderPanelProps) {
  const [twitchChannel, setTwitchChannel] = useState("");
  const [session, setSession] = useState<LiveSessionState | null>(null);
  const [chatFeed, setChatFeed] = useState<LiveChatMessageEvent[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [isBusy, setIsBusy] = useState(false);

  // Bookmark & local cut state
  const [bookmarkLabel, setBookmarkLabel] = useState("");
  const [prePad, setPrePad] = useState(15);
  const [postPad, setPostPad] = useState(20);
  const [vertical1080x1920, setVertical1080x1920] = useState(false);

  const [manualSourcePath, setManualSourcePath] = useState("");
  const [manualStart, setManualStart] = useState("00:00:00");
  const [manualEnd, setManualEnd] = useState("00:00:35");
  const [manualLabel, setManualLabel] = useState("Highlight");
  const [cuttingKey, setCuttingKey] = useState<string | null>(null);
  const [cutResults, setCutResults] = useState<Record<string, LocalCutResult>>({});

  useEffect(() => {
    let active = true;
    const unlisteners: Array<() => void> = [];

    void getLiveSession()
      .then((s) => {
        if (!active) return;
        setSession(s);
        onRecordingStatusChange(s.status === "recording");
        if (s.outputPath) setManualSourcePath(s.outputPath);
      })
      .catch(() => {});

    const setup = async () => {
      const u1 = await onLiveStatus((st) => {
        if (!active) return;
        setSession(st);
        onRecordingStatusChange(st.status === "recording");
        if (st.outputPath) setManualSourcePath(st.outputPath);
      });
      const u2 = await onLiveChat((msg) => {
        if (!active) return;
        setChatFeed((prev) => [...prev.slice(-79), msg]);
      });
      const u3 = await onLiveSpike((sp) => {
        if (!active) return;
        setSession((prev) => {
          if (!prev) return prev;
          if (prev.spikes.some((x) => x.id === sp.id)) return prev;
          return { ...prev, spikes: [...prev.spikes, sp] };
        });
      });
      unlisteners.push(u1, u2, u3);
    };

    void setup();
    return () => {
      active = false;
      unlisteners.forEach((fn) => fn());
    };
  }, [onRecordingStatusChange]);

  const isRecording = session?.status === "recording";

  // Tick local elapsed display every second while recording
  const [, setTick] = useState(0);
  useEffect(() => {
    if (!isRecording) return;
    const id = setInterval(() => {
      setTick((n) => n + 1);
      void getLiveSession()
        .then((s) => setSession(s))
        .catch(() => {});
    }, 1000);
    return () => clearInterval(id);
  }, [isRecording]);

  const handleStart = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!streamUrl.trim()) return;
    setError(null);
    setChatFeed([]);
    setIsBusy(true);
    try {
      const res = await startLiveRecording(streamUrl, twitchChannel);
      setSession(res);
      onRecordingStatusChange(res.status === "recording");
      if (res.outputPath) setManualSourcePath(res.outputPath);
    } catch (err) {
      setError(String(err));
    } finally {
      setIsBusy(false);
    }
  };

  const handleStop = async () => {
    setError(null);
    setIsBusy(true);
    try {
      const res = await stopLiveRecording();
      setSession(res);
      onRecordingStatusChange(false);
    } catch (err) {
      setError(String(err));
    } finally {
      setIsBusy(false);
    }
  };

  const handleBookmark = async () => {
    setError(null);
    try {
      await addLiveBookmark(bookmarkLabel);
      setBookmarkLabel("");
    } catch (err) {
      setError(String(err));
    }
  };

  const handleCutSpike = async (spike: LiveSpikeEvent) => {
    const src = manualSourcePath.trim() || session?.outputPath;
    if (!src) {
      setError("File rekaman sumber belum tersedia.");
      return;
    }
    setError(null);
    setCuttingKey(spike.id);
    const startSecs = Math.max(0, Math.round((spike.offsetSecs - prePad) * 10) / 10);
    const endSecs = Math.round((spike.offsetSecs + postPad) * 10) / 10;
    try {
      const res = await cutLocalClip({
        sourcePath: src,
        startSecs,
        endSecs,
        label: spike.label,
        vertical1080x1920,
      });
      setCutResults((prev) => ({ ...prev, [spike.id]: res }));
    } catch (err) {
      setError(String(err));
    } finally {
      setCuttingKey(null);
    }
  };

  const handleManualCut = async (e: React.FormEvent) => {
    e.preventDefault();
    const src = manualSourcePath.trim();
    if (!src) {
      setError("Pilih atau isi path file rekaman (.ts / .mp4) terlebih dahulu.");
      return;
    }
    const s = parseTime(manualStart);
    const end = parseTime(manualEnd);
    if (s === null || end === null || end <= s) {
      setError("Rentang timestamp manual tidak valid.");
      return;
    }
    setError(null);
    setCuttingKey("manual");
    try {
      const res = await cutLocalClip({
        sourcePath: src,
        startSecs: s,
        endSecs: end,
        label: manualLabel.trim() || "LiveCut",
        vertical1080x1920,
      });
      setCutResults((prev) => ({ ...prev, manual: res }));
    } catch (err) {
      setError(String(err));
    } finally {
      setCuttingKey(null);
    }
  };

  return (
    <div className="flex flex-1 flex-col gap-3 overflow-hidden p-3">
      {/* Recorder Control Bar */}
      <section className="rounded-xl border border-zinc-800/90 bg-[#12151b] p-3.5">
        <form onSubmit={handleStart} className="flex flex-wrap items-end gap-2.5">
          <div className="min-w-[260px] flex-1">
            <label className="mb-1 block text-[11px] font-medium text-zinc-400">
              URL Live Stream (YouTube Live / Twitch / Kick)
            </label>
            <input
              type="text"
              value={streamUrl}
              onChange={(e) => onStreamUrlChange(e.target.value)}
              disabled={isRecording}
              placeholder="https://www.twitch.tv/channel atau https://www.youtube.com/watch?v=..."
              className="w-full rounded-lg border border-zinc-700/80 bg-[#0d0f12] px-3 py-2 text-xs text-zinc-100 placeholder-zinc-500 focus:border-rose-500 focus:outline-none disabled:opacity-60"
            />
          </div>

          <div className="w-48">
            <label className="mb-1 block text-[11px] font-medium text-zinc-400">
              Channel IRC Twitch (opsional)
            </label>
            <input
              type="text"
              value={twitchChannel}
              onChange={(e) => setTwitchChannel(e.target.value)}
              disabled={isRecording}
              placeholder="Auto dari URL Twitch"
              className="w-full rounded-lg border border-zinc-700/80 bg-[#0d0f12] px-3 py-2 text-xs text-zinc-100 placeholder-zinc-500 focus:border-rose-500 focus:outline-none disabled:opacity-60"
            />
          </div>

          {!isRecording ? (
            <button
              type="submit"
              disabled={isBusy || !streamUrl.trim()}
              className="inline-flex items-center gap-1.5 rounded-lg bg-rose-600 px-4 py-2 text-xs font-medium text-white hover:bg-rose-500 disabled:opacity-50"
            >
              {isBusy ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <Radio className="h-3.5 w-3.5" />
              )}
              Mulai Rekam Live
            </button>
          ) : (
            <button
              type="button"
              disabled={isBusy}
              onClick={() => void handleStop()}
              className="inline-flex items-center gap-1.5 rounded-lg bg-zinc-200 px-4 py-2 text-xs font-semibold text-zinc-900 hover:bg-white"
            >
              <Square className="h-3.5 w-3.5 fill-rose-600 text-rose-600" />
              Stop Rekam
            </button>
          )}
        </form>

        <div className="mt-2.5 flex flex-wrap items-center justify-between gap-2 border-t border-zinc-800/80 pt-2.5 text-[11px] text-zinc-400">
          <div className="flex flex-wrap items-center gap-2">
            <span
              className={`inline-flex items-center gap-1.5 rounded px-2 py-0.5 font-medium ${
                isRecording
                  ? "bg-rose-500/20 text-rose-300"
                  : "bg-zinc-800 text-zinc-300"
              }`}
            >
              <span
                className={`h-2 w-2 rounded-full ${
                  isRecording ? "animate-pulse bg-rose-500" : "bg-zinc-500"
                }`}
              />
              {session?.status ?? "idle"}
            </span>
            <span className="font-mono text-zinc-200">
              Durasi: {formatTime(session?.elapsedSecs ?? 0)}
            </span>
            <span
              className={`rounded px-2 py-0.5 ${
                session?.ircConnected
                  ? "bg-purple-500/20 text-purple-300"
                  : "bg-zinc-800/80 text-zinc-500"
              }`}
            >
              {session?.ircConnected
                ? session.ircMode === "YT Live Chat"
                  ? "YT Live Chat"
                  : `IRC ${session.ircMode ?? "Connected"}${
                      session.channelLogin ? ` (#${session.channelLogin})` : ""
                    }`
                : "Chat Offline"}
            </span>
            <span>
              Chat: <strong className="text-zinc-200">{session?.totalChatMessages ?? 0}</strong> (
              <strong className="text-amber-300">{session?.hypeChatMessages ?? 0}</strong> hype)
            </span>
          </div>

          {session?.outputPath && (
            <span className="max-w-md truncate font-mono text-[10px] text-zinc-500">
              File: {session.outputPath}
            </span>
          )}
        </div>
      </section>

      {(error || session?.error) && (
        <div className="flex items-center gap-2 rounded-lg border border-rose-500/30 bg-rose-950/40 px-3.5 py-2 text-xs text-rose-200">
          <AlertTriangle className="h-4 w-4 shrink-0 text-rose-400" />
          <span>{error ?? session?.error}</span>
        </div>
      )}

      <div className="grid flex-1 grid-cols-1 gap-3 overflow-hidden lg:grid-cols-12">
        {/* Left: Spikes + 1080x1920 Vertical Cutter */}
        <section className="flex flex-col gap-3 overflow-hidden rounded-xl border border-zinc-800/90 bg-[#12151b] p-3.5 lg:col-span-7">
          <div className="flex flex-wrap items-center justify-between gap-2 border-b border-zinc-800/80 pb-2.5">
            <div className="flex items-center gap-2">
              <Flame className="h-4 w-4 text-amber-400" />
              <h2 className="text-xs font-semibold text-zinc-100">
                Momen & Chat Spikes ({session?.spikes.length ?? 0})
              </h2>
            </div>

            <div className="flex items-center gap-2 text-[11px]">
              <label className="flex items-center gap-1 text-zinc-400">
                Pre
                <input
                  type="number"
                  min={2}
                  max={120}
                  value={prePad}
                  onChange={(e) => setPrePad(Math.max(2, Number(e.target.value) || 15))}
                  className="w-12 rounded border border-zinc-700 bg-[#0d0f12] px-1.5 py-0.5 font-mono text-zinc-100"
                />
                s
              </label>
              <label className="flex items-center gap-1 text-zinc-400">
                Post
                <input
                  type="number"
                  min={2}
                  max={120}
                  value={postPad}
                  onChange={(e) => setPostPad(Math.max(2, Number(e.target.value) || 20))}
                  className="w-12 rounded border border-zinc-700 bg-[#0d0f12] px-1.5 py-0.5 font-mono text-zinc-100"
                />
                s
              </label>
              <label className="flex cursor-pointer items-center gap-1.5 rounded border border-zinc-700 bg-[#0d0f12] px-2 py-1 text-zinc-200">
                <input
                  type="checkbox"
                  checked={vertical1080x1920}
                  onChange={(e) => setVertical1080x1920(e.target.checked)}
                  className="accent-rose-500"
                />
                1080x1920 Vertical
              </label>
            </div>
          </div>

          {/* Manual Bookmark Bar */}
          <div className="flex gap-2">
            <input
              type="text"
              value={bookmarkLabel}
              onChange={(e) => setBookmarkLabel(e.target.value)}
              placeholder="Label bookmark manual (misal: Clutch / Bug Lucu)..."
              className="flex-1 rounded-lg border border-zinc-700 bg-[#0d0f12] px-2.5 py-1.5 text-xs text-zinc-100 placeholder-zinc-500"
            />
            <button
              type="button"
              disabled={!isRecording}
              onClick={() => void handleBookmark()}
              className="inline-flex items-center gap-1.5 rounded-lg border border-zinc-700 bg-zinc-800 px-3 py-1.5 text-xs font-medium text-zinc-100 hover:bg-zinc-700 disabled:opacity-40"
            >
              <BookmarkPlus className="h-3.5 w-3.5 text-amber-400" />
              Tandai Momen
            </button>
          </div>

          {/* Spikes List */}
          <div className="flex-1 space-y-1.5 overflow-y-auto pr-1">
            {(!session || session.spikes.length === 0) ? (
              <div className="flex h-36 flex-col items-center justify-center gap-1 text-center text-xs text-zinc-500">
                <Video className="h-6 w-6 text-zinc-600" />
                <p>
                  Belum ada spike tercatat. Saat merekam Twitch, lonjakan IRC akan muncul otomatis di sini.
                </p>
              </div>
            ) : (
              session.spikes.map((sp) => {
                const start = Math.max(0, sp.offsetSecs - prePad);
                const end = sp.offsetSecs + postPad;
                const done = cutResults[sp.id];
                const isCutting = cuttingKey === sp.id;
                return (
                  <div
                    key={sp.id}
                    className="rounded-lg border border-zinc-800/80 bg-[#0d0f12] p-2.5 text-xs"
                  >
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <div className="flex flex-wrap items-center gap-2">
                        <span
                          className={`rounded px-1.5 py-0.5 text-[10px] font-semibold uppercase ${
                            sp.source === "irc"
                              ? "bg-purple-500/20 text-purple-300"
                              : "bg-amber-500/20 text-amber-300"
                          }`}
                        >
                          {sp.source} • Z {sp.score}
                        </span>
                        <span className="font-medium text-zinc-100">{sp.label}</span>
                        <span className="font-mono text-[11px] text-zinc-400">
                          @{formatTime(sp.offsetSecs)} ({formatTime(start)}–{formatTime(end)})
                        </span>
                      </div>

                      <div className="flex items-center gap-1.5">
                        {done && (
                          <button
                            type="button"
                            onClick={() => void revealFile(done.outputPath)}
                            className="inline-flex items-center gap-1 rounded border border-emerald-500/40 bg-emerald-950/40 px-2 py-1 text-[11px] text-emerald-300 hover:bg-emerald-900/50"
                          >
                            <FolderOpen className="h-3 w-3" /> Buka File
                          </button>
                        )}
                        <button
                          type="button"
                          disabled={isCutting || (!manualSourcePath.trim() && !session?.outputPath)}
                          onClick={() => void handleCutSpike(sp)}
                          className="inline-flex items-center gap-1 rounded bg-rose-600 px-2.5 py-1 text-[11px] font-medium text-white hover:bg-rose-500 disabled:opacity-40"
                        >
                          {isCutting ? (
                            <Loader2 className="h-3 w-3 animate-spin" />
                          ) : (
                            <Scissors className="h-3 w-3" />
                          )}
                          {vertical1080x1920 ? "Cut 1080x1920" : "Cut 16:9"}
                        </button>
                      </div>
                    </div>
                    {sp.sampleMessages.length > 0 && (
                      <p className="mt-1 truncate text-[10px] text-zinc-500">
                        {sp.sampleMessages.join("  |  ")}
                      </p>
                    )}
                  </div>
                );
              })
            )}
          </div>

          {/* Local File Quick Cut */}
          <form
            onSubmit={handleManualCut}
            className="space-y-2 border-t border-zinc-800/80 pt-2.5 text-xs"
          >
            <div className="flex items-center gap-2">
              <input
                type="text"
                value={manualSourcePath}
                onChange={(e) => setManualSourcePath(e.target.value)}
                placeholder="Path file rekaman lokal (.ts / .mp4)..."
                className="flex-1 rounded-lg border border-zinc-700 bg-[#0d0f12] px-2.5 py-1.5 font-mono text-[11px] text-zinc-100 placeholder-zinc-500"
              />
              <button
                type="button"
                onClick={async () => {
                  const chosen = await pickFilePath("Pilih File Rekaman Live");
                  if (chosen) setManualSourcePath(chosen);
                }}
                className="rounded-lg border border-zinc-700 bg-zinc-800 px-2.5 py-1.5 text-[11px] text-zinc-200 hover:bg-zinc-700"
              >
                Pilih File
              </button>
            </div>
            <div className="flex flex-wrap items-center gap-2">
              <input
                type="text"
                value={manualStart}
                onChange={(e) => setManualStart(e.target.value)}
                className="w-24 rounded border border-zinc-700 bg-[#0d0f12] px-2 py-1 font-mono text-[11px] text-zinc-100"
              />
              <span className="text-zinc-500">–</span>
              <input
                type="text"
                value={manualEnd}
                onChange={(e) => setManualEnd(e.target.value)}
                className="w-24 rounded border border-zinc-700 bg-[#0d0f12] px-2 py-1 font-mono text-[11px] text-zinc-100"
              />
              <input
                type="text"
                value={manualLabel}
                onChange={(e) => setManualLabel(e.target.value)}
                placeholder="Label"
                className="min-w-[100px] flex-1 rounded border border-zinc-700 bg-[#0d0f12] px-2 py-1 text-[11px] text-zinc-100"
              />
              <button
                type="submit"
                disabled={cuttingKey === "manual" || !manualSourcePath.trim()}
                className="inline-flex items-center gap-1 rounded bg-rose-600 px-3 py-1 text-[11px] font-medium text-white hover:bg-rose-500 disabled:opacity-40"
              >
                {cuttingKey === "manual" ? (
                  <Loader2 className="h-3 w-3 animate-spin" />
                ) : (
                  <Scissors className="h-3 w-3" />
                )}
                Cut Manual
              </button>
              {cutResults.manual && (
                <button
                  type="button"
                  onClick={() => void revealFile(cutResults.manual.outputPath)}
                  className="inline-flex items-center gap-1 rounded border border-emerald-500/40 bg-emerald-950/40 px-2 py-1 text-[11px] text-emerald-300"
                >
                  <FolderOpen className="h-3 w-3" /> Buka
                </button>
              )}
            </div>
          </form>
        </section>

        {/* Right: Live IRC Chat Feed */}
        <section className="flex flex-col overflow-hidden rounded-xl border border-zinc-800/90 bg-[#12151b] p-3.5 lg:col-span-5">
          <div className="flex items-center justify-between border-b border-zinc-800/80 pb-2.5">
            <div className="flex items-center gap-2">
              <MessageSquare className="h-4 w-4 text-purple-400" />
              <h2 className="text-xs font-semibold text-zinc-100">
                Live Chat Feed (Twitch IRC / YouTube Live)
              </h2>
            </div>
            <span className="text-[11px] text-zinc-500">
              {chatFeed.length} pesan terbaru
            </span>
          </div>

          <div className="mt-2.5 flex-1 space-y-1 overflow-y-auto pr-1 font-mono text-[11px]">
            {chatFeed.length === 0 ? (
              <p className="py-10 text-center font-sans text-xs text-zinc-500">
                Pesan chat Twitch IRC atau YouTube Live akan tampil real-time di sini saat live recording berjalan.
              </p>
            ) : (
              chatFeed.map((msg, idx) => (
                <div
                  key={`${msg.offsetSecs}-${msg.user}-${idx}`}
                  className={`rounded px-2 py-1 ${
                    msg.isHype
                      ? "border border-amber-500/30 bg-amber-950/30 text-amber-100"
                      : "bg-[#0d0f12] text-zinc-300"
                  }`}
                >
                  <span className="mr-1.5 text-zinc-500">
                    [{formatTime(msg.offsetSecs)}]
                  </span>
                  <span className="mr-1.5 font-semibold text-purple-300">
                    {msg.user}:
                  </span>
                  <span>{msg.text}</span>
                </div>
              ))
            )}
          </div>
        </section>
      </div>
    </div>
  );
}
