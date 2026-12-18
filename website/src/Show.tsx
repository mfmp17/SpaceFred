import { useCallback, useEffect, useRef, useState } from "react";
import { CONFETTI_SECS, drawConfetti } from "./confetti";
import { Download } from "./Download";

type Phase = "still" | "loading" | "live" | "ended";
type Caption = { text: string; high?: boolean } | null;
type ShowApi = {
  phase: Phase;
  time: number;
  duration: number;
  paused: boolean;
  start(o: { context: AudioContext | null; muted: boolean }): Promise<void>;
  setPaused(p: boolean): void;
  seek(t: number): void;
  setMuted(muted: boolean, context: AudioContext | null): void;
  key(n: number): boolean;
  tap(x: number, y: number): boolean;
  destroy(): void;
};

const clock = (s: number) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, "0")}`;

// The player's controls: a quiet strip along the bottom that shows while the pointer moves or the film
// is paused, and is gone otherwise. The fill and the time are written straight to the DOM each frame.
function Controls({ show, shown, paused, muted, captions, onCaptions, onMuted, onToggle }: {
  show: React.RefObject<ShowApi | null>;
  shown: boolean;
  paused: boolean;
  muted: boolean;
  captions: boolean;
  onCaptions: () => void;
  onMuted: () => void;
  onToggle: () => void;
}) {
  const track = useRef<HTMLDivElement>(null);
  const fill = useRef<HTMLDivElement>(null);
  const time = useRef<HTMLSpanElement>(null);
  const drag = useRef<number | null>(null);
  const [over, setOver] = useState(false);
  useEffect(() => {
    let raf = 0;
    const tick = () => {
      const s = show.current;
      if (s && fill.current && time.current) {
        const t = drag.current ?? s.time;
        fill.current.style.transform = `scaleX(${Math.min(1, t / s.duration)})`;
        time.current.textContent = `${clock(t)} / ${clock(s.duration)}`;
      }
      raf = requestAnimationFrame(tick);
    };
    tick();
    return () => cancelAnimationFrame(raf);
  }, [show]);
  const at = (e: React.PointerEvent) => {
    const r = track.current!.getBoundingClientRect();
    return Math.min(1, Math.max(0, (e.clientX - r.left) / r.width)) * (show.current?.duration ?? 0);
  };
  const btn = "grid size-8 place-items-center rounded-full text-white/75 transition-colors hover:bg-white/10 hover:text-white focus-visible:outline-1 focus-visible:outline-white/50";
  return (
    <div
      data-ui="controls"
      onPointerDown={(e) => e.stopPropagation()}
      onPointerEnter={() => setOver(true)}
      onPointerLeave={() => setOver(false)}
      className={`absolute inset-x-0 bottom-0 bg-gradient-to-t from-black/45 to-transparent px-4 pt-10 pb-3 transition-opacity duration-500 focus-within:opacity-100 sm:px-6 ${shown || over ? "opacity-100" : "pointer-events-none opacity-0"}`}
    >
      <div className="flex items-center gap-2 text-[12px] text-white/70">
        <button type="button" data-ui="play" aria-label={paused ? "Play" : "Pause"} onClick={onToggle} className={btn}>
          {paused ? (
            <svg width="14" height="14" viewBox="0 0 14 14" fill="currentColor"><path d="M3.5 1.8v10.4c0 .5.5.8.9.5l8-5.2a.6.6 0 0 0 0-1L4.4 1.3c-.4-.3-.9 0-.9.5Z" /></svg>
          ) : (
            <svg width="14" height="14" viewBox="0 0 14 14" fill="currentColor"><rect x="3" y="2" width="2.8" height="10" rx=".8" /><rect x="8.2" y="2" width="2.8" height="10" rx=".8" /></svg>
          )}
        </button>
        <button type="button" data-ui="restart" aria-label="Restart" onClick={() => show.current?.seek(0)} className={btn}>
          <svg width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round"><path d="M2.5 7a4.5 4.5 0 1 0 1.4-3.3" /><path d="M2.3 1.8v2.6h2.6" /></svg>
        </button>
        <span ref={time} className="w-[84px] text-center tabular-nums" />
        <div
          ref={track}
          data-ui="scrub"
          role="slider"
          aria-label="Seek"
          aria-valuemin={0}
          aria-valuemax={100}
          tabIndex={-1}
          onPointerDown={(e) => {
            e.currentTarget.setPointerCapture(e.pointerId);
            drag.current = at(e);
          }}
          onPointerMove={(e) => {
            if (drag.current !== null) drag.current = at(e);
          }}
          onPointerUp={(e) => {
            if (drag.current === null) return;
            show.current?.seek(at(e));
            drag.current = null;
          }}
          className="group relative flex h-6 flex-1 cursor-pointer items-center"
        >
          <div className="relative h-[3px] w-full overflow-hidden rounded-full bg-white/20 transition-[height] group-hover:h-[5px]">
            <div ref={fill} className="absolute inset-0 origin-left bg-white/80" style={{ transform: "scaleX(0)" }} />
          </div>
        </div>
        <button type="button" data-ui="cc" aria-label="Captions" aria-pressed={captions} onClick={onCaptions} className={`${btn} w-auto px-2 text-[11px] font-semibold tracking-wide ${captions ? "text-white" : ""}`}>
          <span className={captions ? "border-b border-white/80" : ""}>CC</span>
        </button>
        <button type="button" data-ui="mute" aria-label={muted ? "Unmute" : "Mute"} onClick={onMuted} className={btn}>
          <svg width="16" height="14" viewBox="0 0 16 14" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round">
            <path d="M2 5h2.4L8 2v10L4.4 9H2z" fill="currentColor" stroke="none" />
            {muted ? <path d="M10.5 5l3.5 4M14 5l-3.5 4" /> : <path d="M10.6 4.6a3.4 3.4 0 0 1 0 4.8M12.4 2.8a6 6 0 0 1 0 8.4" />}
          </svg>
        </button>
      </div>
    </div>
  );
}

// The still is the study at night with the screen asleep, a Cycles render (show/scenes/study/hero.py)
// that is also the opening plate's first frame. A click anywhere on it starts the film. It is
// 2400 x 1500; the view covers the section, centred on the monitor as far as the frame allows (as the
// plate is, so the cut to the film doesn't move).
const EX = { w: 2400, h: 1500, focus: [0.401, 0.431] };

function Still({ onStart, live }: { onStart: () => void; live: boolean }) {
  const ref = useRef<SVGSVGElement>(null);
  const [vb, setVb] = useState(`0 0 ${EX.w} ${EX.h}`);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(() => {
      const r = el.getBoundingClientRect();
      if (!r.width || !r.height) return;
      const A = r.width / r.height;
      const w = A > EX.w / EX.h ? EX.w : EX.h * A;
      const h = A > EX.w / EX.h ? EX.w / A : EX.h;
      const x = Math.min(EX.w - w, Math.max(0, EX.focus[0] * EX.w - w / 2));
      const y = Math.min(EX.h - h, Math.max(0, EX.focus[1] * EX.h - h / 2));
      setVb(`${x.toFixed(1)} ${y.toFixed(1)} ${w.toFixed(1)} ${h.toFixed(1)}`);
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  return (
    <svg
      ref={ref}
      viewBox={vb}
      preserveAspectRatio="xMidYMid slice"
      role="button"
      tabIndex={0}
      aria-label="Play"
      onClick={onStart}
      onKeyDown={(e) => (e.key === "Enter" || e.key === " ") && (e.preventDefault(), onStart())}
      className={`absolute inset-0 size-full cursor-pointer outline-none transition-opacity duration-700 ${live ? "pointer-events-none opacity-0" : "opacity-100"}`}
    >
      <image href={`${import.meta.env.BASE_URL}show/renders/intro.jpg`} width={EX.w} height={EX.h} />
    </svg>
  );
}

function newContext(): AudioContext | null {
  try {
    const C = window.AudioContext || (window as unknown as { webkitAudioContext: typeof AudioContext }).webkitAudioContext;
    return C ? new C() : null;
  } catch {
    return null;
  }
}

// the black between the last cut and the card (main.js's CARD_AT; capture.ts steps the same)
const CARD_MS = 750;

// The card's confetti over everything but the buttons. Live, it runs on its own clock from the card's
// first frame; in an export (?capture) the stepper draws each frame through window.__confetti(t).
function Confetti() {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const cv = ref.current;
    if (!cv || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    const ctx = cv.getContext("2d");
    if (!ctx) return;
    const dpr = Math.min(2, window.devicePixelRatio || 1);
    const size = () => {
      cv.width = Math.round(cv.clientWidth * dpr);
      cv.height = Math.round(cv.clientHeight * dpr);
    };
    size();
    const draw = (t: number) => {
      if (cv.width !== Math.round(cv.clientWidth * dpr)) size();
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      drawConfetti(ctx, t, cv.clientWidth, cv.clientHeight);
    };
    if (new URLSearchParams(location.search).has("capture")) {
      (window as unknown as { __confetti?: (t: number) => void }).__confetti = draw;
      draw(0);
      return () => void delete (window as unknown as { __confetti?: unknown }).__confetti;
    }
    const t0 = performance.now();
    let raf = 0;
    const frame = () => {
      const t = (performance.now() - t0) / 1000;
      draw(t);
      if (t < CONFETTI_SECS) raf = requestAnimationFrame(frame);
    };
    frame();
    return () => cancelAnimationFrame(raf);
  }, []);
  return <canvas ref={ref} aria-hidden="true" data-ui="confetti" className="pointer-events-none absolute inset-0 size-full" />;
}

export function Show({ header, hero }: { header: React.ReactNode; hero: (start: () => void) => React.ReactNode }) {
  const section = useRef<HTMLElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const show = useRef<ShowApi | null>(null);
  const context = useRef<AudioContext | null>(null);
  const [phase, setPhase] = useState<Phase>("still");
  const [card, setCard] = useState(false);
  // an export (?capture) is a video for sharing: the card shows the address instead of buttons
  const [exported, setExported] = useState(false);
  const cardTimer = useRef(0);
  const [caption, setCaption] = useState<Caption>(null);
  const [hint, setHint] = useState(false);
  const [cc, setCc] = useState<boolean | null>(null);
  const [touch, setTouch] = useState(false);
  // the CC button shows while the pointer moves (or a key is pressed), then gets out of the picture
  const [awake, setAwake] = useState(true);
  const [paused, setPaused] = useState(false);
  const [muted, setMuted] = useState(false);
  // a click before the engine has loaded starts the film as soon as it has
  const pending = useRef(false);

  useEffect(() => {
    setTouch(matchMedia("(hover: none) and (pointer: coarse)").matches);
    const params = new URLSearchParams(location.search);
    const capture = params.has("capture");
    setExported(capture);
    const reduced = matchMedia("(prefers-reduced-motion: reduce)").matches || params.has("reduced");
    let cancelled = false;
    const load = () =>
      import("./show/main.js").then(({ createShow }) => {
        if (cancelled || !canvas.current) return;
        show.current = createShow({
          canvas: canvas.current,
          base: new URL(`${import.meta.env.BASE_URL}show/`, document.baseURI).href,
          capture,
          reduced,
          on: {
            phase: (p: Phase) => {
              setPhase(p);
              // a hard cut: the last image, a moment of black and silence, then the card, with no fades
              clearTimeout(cardTimer.current);
              if (p === "ended") cardTimer.current = window.setTimeout(() => setCard(true), capture ? 0 : CARD_MS);
              if (p === "live") setCard(false);
            },
            caption: (c: Caption) => setCaption(c),
            paused: (p: boolean) => setPaused(p),
            hint: (h: boolean) => setHint(h),
          },
        }) as ShowApi;
        if (pending.current) {
          pending.current = false;
          setCard(false);
          void show.current.start({ context: context.current, muted: false });
        }
      });
    // The engine is small; the voice bank and WebGPU wait for the key press.
    const idle = (window as unknown as { requestIdleCallback?: (f: () => void, o?: object) => number }).requestIdleCallback;
    if (capture) void load();
    else if (idle) idle(() => void load(), { timeout: 1200 });
    else window.setTimeout(() => void load(), 300);
    return () => {
      cancelled = true;
      show.current?.destroy();
      show.current = null;
    };
  }, []);

  const start = useCallback(() => {
    // the AudioContext is made inside the click, whenever the film itself gets going
    if (!context.current) context.current = newContext();
    const s = show.current;
    if (!s) {
      pending.current = true;
      return;
    }
    if (s.phase !== "still" && s.phase !== "ended") return;
    setCard(false);
    setPaused(false);
    void s.start({ context: context.current, muted });
  }, [muted]);

  const toggle = useCallback(() => {
    const s = show.current;
    if (s?.phase === "live") s.setPaused(!s.paused);
  }, []);
  const toggleMute = useCallback(() => {
    const m = !muted;
    setMuted(m);
    show.current?.setMuted(m, context.current);
  }, [muted]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.metaKey || e.ctrlKey) return;
      const s0 = show.current;
      if (s0?.phase === "live" && !e.altKey) {
        const onButton = e.target instanceof HTMLElement && e.target.closest("button, a, input");
        if (e.code === "Space" && !onButton) {
          e.preventDefault();
          s0.setPaused(!s0.paused);
          return;
        }
        if (e.code === "ArrowLeft" || e.code === "ArrowRight") {
          e.preventDefault();
          s0.seek(s0.time + (e.code === "ArrowLeft" ? -5 : 5));
          return;
        }
        if (e.code === "KeyM") {
          toggleMute();
          return;
        }
      }
      const m = /^Digit(\d)$/.exec(e.code);
      if (!m) return;
      const n = Number(m[1]);
      const s = show.current;
      if (!s) {
        if (n === 1 && e.altKey) start();
        return;
      }
      if (s.phase === "still" && n === 1) {
        e.preventDefault();
        start();
      } else if (s.phase === "live" && e.altKey && s.key(n)) e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [start, toggleMute]);

  useEffect(() => {
    if (phase !== "live") return;
    let timer = 0;
    const wake = () => {
      setAwake(true);
      window.clearTimeout(timer);
      timer = window.setTimeout(() => setAwake(false), 2500);
    };
    wake();
    const events = ["pointermove", "pointerdown", "keydown"] as const;
    for (const e of events) window.addEventListener(e, wake);
    return () => {
      window.clearTimeout(timer);
      for (const e of events) window.removeEventListener(e, wake);
    };
  }, [phase]);

  // a click on the picture pauses and plays, like any video; a tap on the workspace bar during
  // "your turn" switches instead
  const onTap = (e: React.PointerEvent) => {
    const r = canvas.current?.getBoundingClientRect();
    if (r && show.current?.tap(e.clientX - r.left, e.clientY - r.top)) return;
    if (e.button === 0) toggle();
  };

  const captions = cc ?? false;
  const live = phase === "live" || phase === "loading";

  return (
    <section
      ref={section}
      data-phase={phase}
      aria-label="Spaceman"
      className="relative h-[100svh] min-h-[480px] w-full overflow-hidden bg-[#08080a] select-none"
    >
      {phase !== "ended" && <Still onStart={start} live={phase === "live"} />}
      <canvas ref={canvas} aria-hidden="true" onPointerDown={onTap} className={`absolute inset-0 size-full ${phase === "live" ? "opacity-100" : "pointer-events-none opacity-0"}`} />

      <div className={`pointer-events-none absolute inset-x-0 top-0 transition-opacity duration-500 ${live || phase === "ended" ? "opacity-0" : "opacity-100"}`}>
        <div className={live || phase === "ended" ? "" : "pointer-events-auto"}>{header}</div>
      </div>

      {/* the title and the two ways in, over a scrim that only darkens the bottom of the still */}
      <div className={`pointer-events-none absolute inset-x-0 bottom-0 transition-opacity duration-500 ${live || phase === "ended" ? "invisible opacity-0" : "opacity-100"}`}>
        <div aria-hidden="true" className="hero-scrim absolute inset-x-0 bottom-0 h-[min(70svh,560px)]" />
        <div className="relative">{hero(start)}</div>
      </div>

      {live && (
        <Controls show={show} shown={awake || paused} paused={paused} muted={muted} captions={captions} onCaptions={() => setCc(!captions)} onMuted={toggleMute} onToggle={toggle} />
      )}

      {captions && caption && phase === "live" && (
        <p aria-live="polite" className={`pointer-events-none absolute inset-x-0 ${caption.high ? "bottom-[64%]" : "bottom-[17%]"} mx-auto w-fit max-w-[min(90vw,46rem)] rounded-lg bg-black/70 px-4 py-2 text-center text-[clamp(15px,2.1vw,21px)] leading-snug text-[#f4f2ee]`}>
          {caption.text}
        </p>
      )}

      {hint && phase === "live" && (
        <p data-ui="hint" className="pointer-events-none absolute inset-x-0 bottom-[26%] mx-auto w-fit rounded-full bg-black/70 px-4 py-2 text-[15px] text-[#ece9e3] backdrop-blur">
          {touch ? "Your turn. Tap a workspace in the bar." : "Your turn. Try ⌥2, then ⌥3."}
        </p>
      )}

      {phase === "ended" && (
        // black and dead silence for a breath, then the card, the confetti and the cheer, all at once
        <div className={`absolute inset-0 ${card ? "bg-[#0a0a0c]" : "bg-black"}`}>
          <div
            data-ui="card"
            className={`relative flex size-full flex-col items-center justify-center gap-8 px-6 text-center ${card ? "" : "invisible"}`}
            style={{ background: "radial-gradient(110% 75% at 50% -12%, #23232b 0%, #141418 42%, #0a0a0c 72%), #0a0a0c" }}
          >
            <img src={`${import.meta.env.BASE_URL}icon-512.png`} alt="" width={104} height={104} className="size-[clamp(80px,9vw,104px)] rounded-[23%] shadow-[0_0_0_1px_rgba(255,255,255,.06),0_18px_40px_-12px_rgba(0,0,0,.8)]" />
            <div className="flex flex-col items-center gap-1.5">
              <p className="text-[clamp(30px,4vw,44px)] leading-none font-semibold tracking-[-0.02em] text-[#f5f5f7]">Spaceman</p>
              <p className="text-[clamp(16px,1.7vw,19px)] text-[#8e8e93]">For your windows.</p>
            </div>
            {exported ? (
              <p data-ui="url" className="rounded-full bg-white/[0.07] px-5 py-2.5 text-[clamp(17px,1.9vw,21px)] font-medium tracking-[-0.01em] text-[#f5f5f7] shadow-[inset_0_0_0_1px_rgba(255,255,255,.08)]">
                anoma.ly/spaceman
              </p>
            ) : (
              <>
              <Download align="center" />
              <button type="button" data-ui="again" onClick={start} className="text-[13px] text-[#8e8e93] underline-offset-4 transition-colors hover:text-[#f5f5f7] hover:underline">
                Watch again
              </button>
              </>
            )}
            {card && <Confetti />}
          </div>
        </div>
      )}
    </section>
  );
}
