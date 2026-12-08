import { useEffect, useRef } from "react";
import { Terminal, type ITheme } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { WebLinksAddon } from "@xterm/addon-web-links";
import { transport } from "../transport";
import { useTheme } from "../lib/theme";

const MONO_FALLBACK =
  '"SFMono-Regular", "Cascadia Code", "Consolas", "Liberation Mono", monospace';

/**
 * Replies xterm generates for the PTY's queries. They must reach the shell but
 * are not a user keypress and must not take an agent-owned terminal over.
 */
const EMULATOR_REPLY =
  /^(?:\x1b\[(?:\d+;\d+R|[?>]?[\d;]*c|[IO])|\x1b\][0-9]+;[^\x07\x1b]*(?:\x07|\x1b\\))$/;

function cssVar(name: string, fallback: string): string {
  if (typeof window === "undefined") return fallback;
  const value = getComputedStyle(document.documentElement)
    .getPropertyValue(name)
    .trim();
  return value || fallback;
}

/** xterm cannot read CSS variables, so resolve the current palette here. */
function terminalTheme(dark: boolean): ITheme {
  const background = cssVar("--surface", dark ? "#1b1d21" : "#ffffff");
  const foreground = cssVar("--text", dark ? "#e8eaed" : "#1f2328");
  const selection = cssVar("--blue-soft", dark ? "#1d293f" : "#edf3fe");
  return {
    background,
    foreground,
    cursor: foreground,
    cursorAccent: background,
    selectionBackground: selection,
    selectionInactiveBackground: selection,
    black: dark ? "#3b3f46" : "#24292f",
    red: dark ? "#ff7a7a" : "#cf222e",
    green: dark ? "#4ed17e" : "#1a7f37",
    yellow: dark ? "#f7ad31" : "#9a6700",
    blue: dark ? "#7aaaff" : "#0969da",
    magenta: dark ? "#d2a8ff" : "#8250df",
    cyan: dark ? "#76e3ea" : "#1b7c83",
    white: dark ? "#d0d7de" : "#6e7781",
    brightBlack: dark ? "#6e7681" : "#57606a",
    brightRed: dark ? "#ffa198" : "#a40e26",
    brightGreen: dark ? "#7ee787" : "#2da44e",
    brightYellow: dark ? "#f2cc60" : "#bf8700",
    brightBlue: dark ? "#a5c9ff" : "#218bff",
    brightMagenta: dark ? "#e2c5ff" : "#a475f9",
    brightCyan: dark ? "#a5f3fc" : "#3192aa",
    brightWhite: dark ? "#f0f6fc" : "#8c959f",
  };
}

/**
 * One xterm.js screen bound to a PTY session. Input travels as raw `onData`
 * strings (Ctrl-C, arrows and pasted text included) and output arrives from
 * `ChatEvent::Terminal`, with one snapshot for history when the tab opens.
 */
export function XTermView({
  sessionId,
  active,
}: {
  sessionId: string;
  active: boolean;
}) {
  const host = useRef<HTMLDivElement>(null);
  const termRef = useRef<Terminal | null>(null);
  const { resolvedTheme, palette } = useTheme();
  const dark = resolvedTheme === "dark";

  useEffect(() => {
    const node = host.current;
    if (!node) return;

    const term = new Terminal({
      allowTransparency: false,
      cursorBlink: true,
      fontFamily: cssVar("--mono", MONO_FALLBACK),
      fontSize: 12,
      lineHeight: 1.25,
      scrollback: 5000,
      theme: terminalTheme(dark),
    });
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.loadAddon(new WebLinksAddon());
    term.open(node);
    termRef.current = term;

    const fitNow = () => {
      try {
        fit.fit();
      } catch {
        // The panel can be measured before it has a size.
      }
    };
    const frame = requestAnimationFrame(fitNow);
    const observer =
      typeof ResizeObserver === "undefined"
        ? null
        : new ResizeObserver(() => fitNow());
    observer?.observe(node);

    const dataSubscription = term.onData((data) => {
      const write = EMULATOR_REPLY.test(data)
        ? transport.userTerminalWrite(sessionId, data)
        : transport.userTerminalInput(sessionId, data);
      void write.catch(() => {});
    });
    const resizeSubscription = term.onResize(({ cols, rows }) => {
      void transport.userTerminalResize(sessionId, cols, rows).catch(() => {});
    });

    let cancelled = false;
    let unsubscribe: (() => void) | null = null;
    // Subscribe before the history snapshot so live output is not lost while
    // the request is in flight; a small overlap is preferable to a gap.
    void transport
      .subscribe((event) => {
        if (event.type !== "terminal" || event.session_id !== sessionId) return;
        if (event.event === "data") {
          const chunk = event.data?.data;
          if (typeof chunk === "string") term.write(chunk);
        } else if (event.event === "exit") {
          term.write("\r\n[process exited]\r\n");
        }
      })
      .then((dispose) => {
        if (cancelled) dispose();
        else unsubscribe = dispose;
      })
      .catch(() => {});

    void transport
      .userTerminalSnapshot(sessionId)
      .then((snapshot) => {
        if (!cancelled && snapshot.data) term.write(snapshot.data);
      })
      .catch(() => {});

    term.focus();

    return () => {
      cancelled = true;
      cancelAnimationFrame(frame);
      observer?.disconnect();
      dataSubscription.dispose();
      resizeSubscription.dispose();
      unsubscribe?.();
      term.dispose();
      termRef.current = null;
    };
    // Recreate only when the PTY session changes; theme updates in place.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sessionId]);

  useEffect(() => {
    const term = termRef.current;
    if (term) term.options.theme = terminalTheme(dark);
  }, [dark, palette]);

  useEffect(() => {
    if (active) termRef.current?.focus();
  }, [active]);

  return <div className="xterm-host" ref={host} />;
}
