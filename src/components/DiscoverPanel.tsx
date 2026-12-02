import { useState } from "react";
import {
  AlertTriangle,
  Check,
  Copy,
  Flame,
  Loader2,
  Radio,
  RefreshCw,
  Search,
  Sparkles,
  TrendingUp,
} from "lucide-react";
import { discoverStreams, discoverTrends } from "../lib/tauriApi";
import { formatTime } from "../lib/time";
import type { StreamSearchResponse, TrendSearchResponse } from "../types/clip";

interface DiscoverPanelProps {
  onLoadUrl: (url: string) => void;
  onRecordLiveUrl?: (url: string) => void;
}

const PRESET_TOPICS = ["gta 6", "valorant", "minecraft", "podcast"];
const HOURS_OPTIONS = [
  { label: "6j", value: 6 },
  { label: "12j", value: 12 },
  { label: "24j", value: 24 },
  { label: "48j", value: 48 },
];

function formatCompactCount(n: number): string {
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1)}M`;
  if (n >= 1_000) return `${(n / 1_000).toFixed(1)}K`;
  return String(n);
}

function formatDurationShort(secs: number | null): string {
  if (secs === null || !Number.isFinite(secs) || secs < 0) return "";
  const h = Math.floor(secs / 3600);
  const m = Math.floor((secs % 3600) / 60);
  if (h > 0) return `${h}j ${m}m`;
  return `${m}m`;
}

export function DiscoverPanel({ onLoadUrl, onRecordLiveUrl }: DiscoverPanelProps) {
  const [subTab, setSubTab] = useState<"trends" | "streams">("trends");
  const [query, setQuery] = useState("gta 6");
  const [hours, setHours] = useState(24);
  const [includeKick, setIncludeKick] = useState(false);

  const [isLoading, setIsLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [trendResult, setTrendResult] = useState<TrendSearchResponse | null>(null);
  const [streamResult, setStreamResult] = useState<StreamSearchResponse | null>(null);
  const [copiedUrl, setCopiedUrl] = useState<string | null>(null);

  const runSearch = async (forceRefresh = false, overrideQuery?: string) => {
    const q = (overrideQuery ?? query).trim();
    if (!q) return;
    setError(null);
    setIsLoading(true);
    try {
      if (subTab === "trends") {
        const res = await discoverTrends({
          query: q,
          hours,
          limit: 20,
          forceRefresh,
        });
        setTrendResult(res);
      } else {
        const res = await discoverStreams({
          query: q,
          limit: 15,
          includeKick,
          forceRefresh,
        });
        setStreamResult(res);
      }
    } catch (err) {
      setError(String(err));
    } finally {
      setIsLoading(false);
    }
  };

  const handleCopy = async (url: string) => {
    try {
      await navigator.clipboard.writeText(url);
      setCopiedUrl(url);
      setTimeout(() => setCopiedUrl((cur) => (cur === url ? null : cur)), 1500);
    } catch {
      // Ignore clipboard failures in restricted environments
    }
  };

  const activeWarnings =
    subTab === "trends"
      ? trendResult?.warnings ?? []
      : streamResult?.warnings ?? [];
  const isCached =
    subTab === "trends" ? trendResult?.cached : streamResult?.cached;

  return (
    <div className="flex flex-1 flex-col gap-3 overflow-hidden p-3">
      {/* Controls Card */}
      <section className="rounded-xl border border-zinc-800/90 bg-[#12151b] p-3.5">
        <div className="flex flex-wrap items-center justify-between gap-3 border-b border-zinc-800/80 pb-3">
          <div className="flex items-center gap-1.5">
            <button
              type="button"
              onClick={() => setSubTab("trends")}
              className={`inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium transition ${
                subTab === "trends"
                  ? "bg-rose-600 text-white"
                  : "bg-[#0d0f12] text-zinc-400 hover:text-zinc-200"
              }`}
            >
              <TrendingUp className="h-3.5 w-3.5" />
              Trend Radar (YouTube)
            </button>
            <button
              type="button"
              onClick={() => setSubTab("streams")}
              className={`inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium transition ${
                subTab === "streams"
                  ? "bg-rose-600 text-white"
                  : "bg-[#0d0f12] text-zinc-400 hover:text-zinc-200"
              }`}
            >
              <Radio className="h-3.5 w-3.5" />
              Live Streams (YT / Twitch / Kick)
            </button>
          </div>

          <div className="flex flex-wrap items-center gap-2 text-xs">
            {subTab === "trends" ? (
              <div className="flex items-center gap-1 rounded-lg border border-zinc-800 bg-[#0d0f12] p-0.5">
                {HOURS_OPTIONS.map((opt) => (
                  <button
                    key={opt.value}
                    type="button"
                    onClick={() => setHours(opt.value)}
                    className={`rounded-md px-2 py-1 text-[11px] font-medium transition ${
                      hours === opt.value
                        ? "bg-zinc-700 text-white"
                        : "text-zinc-400 hover:text-zinc-200"
                    }`}
                  >
                    {opt.label}
                  </button>
                ))}
              </div>
            ) : (
              <label className="flex cursor-pointer items-center gap-1.5 rounded-lg border border-zinc-800 bg-[#0d0f12] px-2.5 py-1.5 text-[11px] text-zinc-300">
                <input
                  type="checkbox"
                  checked={includeKick}
                  onChange={(e) => setIncludeKick(e.target.checked)}
                  className="accent-rose-500"
                />
                Sertakan Kick (best-effort)
              </label>
            )}

            {isCached && (
              <span className="rounded-md border border-sky-500/30 bg-sky-950/40 px-2 py-1 text-[11px] text-sky-300">
                Cached (10m)
              </span>
            )}
          </div>
        </div>

        <form
          className="mt-3 flex flex-wrap items-center gap-2"
          onSubmit={(e) => {
            e.preventDefault();
            void runSearch(false);
          }}
        >
          <div className="relative min-w-[240px] flex-1">
            <Search className="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-zinc-500" />
            <input
              type="text"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Kata kunci topik atau game (contoh: gta 6, valorant, podcast...)"
              className="w-full rounded-lg border border-zinc-700/80 bg-[#0d0f12] py-2 pl-9 pr-3 text-sm text-zinc-100 placeholder-zinc-500 focus:border-rose-500 focus:outline-none"
            />
          </div>

          <button
            type="submit"
            disabled={isLoading || !query.trim()}
            className="inline-flex items-center gap-1.5 rounded-lg bg-rose-600 px-4 py-2 text-xs font-medium text-white hover:bg-rose-500 disabled:opacity-50"
          >
            {isLoading ? (
              <>
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
                Mencari...
              </>
            ) : (
              <>
                <Search className="h-3.5 w-3.5" />
                Cari
              </>
            )}
          </button>

          <button
            type="button"
            disabled={isLoading || !query.trim()}
            onClick={() => void runSearch(true)}
            title="Bypass cache dan ambil data terbaru"
            className="inline-flex items-center gap-1.5 rounded-lg border border-zinc-700 bg-[#0d0f12] px-3 py-2 text-xs text-zinc-300 hover:bg-zinc-800 disabled:opacity-40"
          >
            <RefreshCw className="h-3.5 w-3.5" />
            Refresh
          </button>
        </form>

        <div className="mt-2.5 flex flex-wrap items-center gap-1.5">
          <span className="text-[11px] text-zinc-500">Topik cepat:</span>
          {PRESET_TOPICS.map((topic) => (
            <button
              key={topic}
              type="button"
              onClick={() => {
                setQuery(topic);
                void runSearch(false, topic);
              }}
              className="rounded-md border border-zinc-800 bg-[#0d0f12] px-2 py-0.5 text-[11px] text-zinc-300 hover:border-zinc-700 hover:text-white"
            >
              {topic}
            </button>
          ))}
        </div>
      </section>

      {error && (
        <div className="flex items-center gap-2 rounded-lg border border-rose-500/30 bg-rose-950/40 px-3.5 py-2 text-xs text-rose-200">
          <AlertTriangle className="h-4 w-4 shrink-0 text-rose-400" />
          <span>{error}</span>
        </div>
      )}

      {activeWarnings.length > 0 && (
        <div className="space-y-1 rounded-lg border border-amber-500/30 bg-amber-950/30 px-3.5 py-2 text-xs text-amber-200">
          {activeWarnings.map((w, idx) => (
            <div key={idx} className="flex items-center gap-2">
              <AlertTriangle className="h-3.5 w-3.5 shrink-0 text-amber-400" />
              <span>{w}</span>
            </div>
          ))}
        </div>
      )}

      {/* Results List */}
      <section className="flex-1 overflow-y-auto rounded-xl border border-zinc-800/90 bg-[#12151b] p-3">
        {subTab === "trends" ? (
          trendResult === null ? (
            <EmptyHint
              icon={<TrendingUp className="h-8 w-8 text-zinc-600" />}
              text="Klik Cari untuk memindai video YouTube terbaru dengan laju views/jam tertinggi."
            />
          ) : trendResult.items.length === 0 ? (
            <EmptyHint
              icon={<TrendingUp className="h-8 w-8 text-zinc-600" />}
              text={`Tidak ditemukan video non-live dalam ${trendResult.hours} jam terakhir untuk "${trendResult.query}".`}
            />
          ) : (
            <div className="grid grid-cols-1 gap-2.5 xl:grid-cols-2">
              {trendResult.items.map((item) => (
                <div
                  key={item.id || item.url}
                  className="flex gap-3 rounded-lg border border-zinc-800/80 bg-[#0d0f12] p-2.5"
                >
                  <div className="relative h-20 w-36 shrink-0 overflow-hidden rounded bg-zinc-900">
                    {item.thumbnail && (
                      <img
                        src={item.thumbnail}
                        alt={item.title}
                        className="h-full w-full object-cover"
                      />
                    )}
                    {item.durationSec > 0 && (
                      <span className="absolute bottom-1 right-1 rounded bg-black/80 px-1 py-0.5 font-mono text-[10px] text-zinc-100">
                        {formatTime(item.durationSec)}
                      </span>
                    )}
                  </div>

                  <div className="flex min-w-0 flex-1 flex-col justify-between gap-1.5">
                    <div>
                      <div className="flex flex-wrap items-center gap-1.5">
                        <span className="rounded bg-rose-500/15 px-1.5 py-0.5 text-[10px] font-semibold uppercase text-rose-300">
                          YouTube
                        </span>
                        <span className="inline-flex items-center gap-1 rounded bg-emerald-500/15 px-1.5 py-0.5 font-mono text-[10px] font-semibold text-emerald-300">
                          <Flame className="h-3 w-3" />
                          {formatCompactCount(Math.round(item.viewsPerHour))}/jam
                        </span>
                        {item.hasHeatmap && (
                          <span className="inline-flex items-center gap-1 rounded bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-medium text-amber-300">
                            <Sparkles className="h-2.5 w-2.5" />
                            Most Replayed
                          </span>
                        )}
                      </div>
                      <h3 className="mt-1 line-clamp-2 text-xs font-medium text-zinc-100">
                        {item.title}
                      </h3>
                      <p className="mt-0.5 truncate text-[11px] text-zinc-400">
                        {item.channel} • {formatCompactCount(item.views)} views •{" "}
                        {item.ageHours}j lalu
                      </p>
                    </div>

                    <div className="flex items-center gap-2">
                      <button
                        type="button"
                        onClick={() => onLoadUrl(item.url)}
                        className="rounded-md bg-rose-600 px-2.5 py-1 text-[11px] font-medium text-white hover:bg-rose-500"
                      >
                        Muat ke Clipper
                      </button>
                      <button
                        type="button"
                        onClick={() => void handleCopy(item.url)}
                        className="inline-flex items-center gap-1 rounded-md border border-zinc-700 px-2 py-1 text-[11px] text-zinc-300 hover:bg-zinc-800"
                      >
                        {copiedUrl === item.url ? (
                          <>
                            <Check className="h-3 w-3 text-emerald-400" /> Disalin
                          </>
                        ) : (
                          <>
                            <Copy className="h-3 w-3" /> URL
                          </>
                        )}
                      </button>
                    </div>
                  </div>
                </div>
              ))}
            </div>
          )
        ) : streamResult === null ? (
          <EmptyHint
            icon={<Radio className="h-8 w-8 text-zinc-600" />}
            text="Klik Cari untuk menemukan live stream aktif paling ramai di YouTube & Twitch."
          />
        ) : streamResult.items.length === 0 ? (
          <EmptyHint
            icon={<Radio className="h-8 w-8 text-zinc-600" />}
            text={`Tidak ada live stream aktif ditemukan untuk "${streamResult.query}".`}
          />
        ) : (
          <div className="grid grid-cols-1 gap-2.5 xl:grid-cols-2">
            {streamResult.items.map((item) => (
              <div
                key={`${item.platform}-${item.url}`}
                className="flex gap-3 rounded-lg border border-zinc-800/80 bg-[#0d0f12] p-2.5"
              >
                <div className="relative h-20 w-36 shrink-0 overflow-hidden rounded bg-zinc-900">
                  {item.previewUrl && (
                    <img
                      src={item.previewUrl}
                      alt={item.title}
                      className="h-full w-full object-cover"
                    />
                  )}
                  <span className="absolute left-1 top-1 rounded bg-rose-600 px-1.5 py-0.5 text-[10px] font-bold uppercase text-white">
                    LIVE
                  </span>
                </div>

                <div className="flex min-w-0 flex-1 flex-col justify-between gap-1.5">
                  <div>
                    <div className="flex flex-wrap items-center gap-1.5">
                      <PlatformBadge platform={item.platform} />
                      <span className="rounded bg-emerald-500/15 px-1.5 py-0.5 font-mono text-[10px] font-semibold text-emerald-300">
                        {formatCompactCount(item.viewers)} viewers
                      </span>
                      {item.liveForSecs !== null && (
                        <span className="text-[10px] text-zinc-400">
                          Live {formatDurationShort(item.liveForSecs)}
                        </span>
                      )}
                    </div>
                    <h3 className="mt-1 line-clamp-2 text-xs font-medium text-zinc-100">
                      {item.title}
                    </h3>
                    <p className="mt-0.5 truncate text-[11px] text-zinc-400">
                      {item.channel}
                    </p>
                  </div>

                  <div className="flex items-center gap-2">
                    {onRecordLiveUrl && (
                      <button
                        type="button"
                        onClick={() => onRecordLiveUrl(item.url)}
                        className="inline-flex items-center gap-1 rounded-md bg-rose-600 px-2.5 py-1 text-[11px] font-medium text-white hover:bg-rose-500"
                      >
                        <Radio className="h-3 w-3" />
                        Rekam Live
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={() => onLoadUrl(item.url)}
                      className="rounded-md border border-zinc-700 bg-zinc-800 px-2.5 py-1 text-[11px] font-medium text-zinc-200 hover:bg-zinc-700"
                    >
                      Muat ke Clipper
                    </button>
                    <button
                      type="button"
                      onClick={() => void handleCopy(item.url)}
                      className="inline-flex items-center gap-1 rounded-md border border-zinc-700 px-2 py-1 text-[11px] text-zinc-300 hover:bg-zinc-800"
                    >
                      {copiedUrl === item.url ? (
                        <>
                          <Check className="h-3 w-3 text-emerald-400" /> Disalin
                        </>
                      ) : (
                        <>
                          <Copy className="h-3 w-3" /> URL
                        </>
                      )}
                    </button>
                  </div>
                </div>
              </div>
            ))}
          </div>
        )}
      </section>
    </div>
  );
}

function PlatformBadge({ platform }: { platform: string }) {
  const lower = platform.toLowerCase();
  const cls =
    lower === "twitch"
      ? "bg-purple-500/20 text-purple-300"
      : lower === "kick"
        ? "bg-lime-500/20 text-lime-300"
        : "bg-rose-500/20 text-rose-300";
  return (
    <span className={`rounded px-1.5 py-0.5 text-[10px] font-semibold ${cls}`}>
      {platform}
    </span>
  );
}

function EmptyHint({ icon, text }: { icon: React.ReactNode; text: string }) {
  return (
    <div className="flex h-full min-h-[240px] flex-col items-center justify-center gap-2 text-center text-xs text-zinc-500">
      {icon}
      <p className="max-w-md">{text}</p>
    </div>
  );
}
