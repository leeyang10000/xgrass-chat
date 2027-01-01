export const PLAYER_CLICK_DELAY_MS = 250;

export type PlayerClickGate = {
  handleClick: (detail?: number) => void;
  handleDblClick: () => void;
  dispose: () => void;
};

/** Clicking the picture dismisses an open menu; only a clear picture click toggles play. */
export function playbackClickAction(overlayOpen: boolean): "dismiss" | "toggle" {
  return overlayOpen ? "dismiss" : "toggle";
}

/**
 * Single click plays/pauses after a short wait. A double-click cancels that
 * wait so fullscreen can toggle without flipping playback.
 */
export function createPlayerClickGate(options: {
  onClick: () => void;
  onDblClick: () => void;
  delay?: number;
  schedule?: (fn: () => void, ms: number) => number;
  cancel?: (id: number) => void;
}): PlayerClickGate {
  const delay = options.delay ?? PLAYER_CLICK_DELAY_MS;
  const schedule = options.schedule ?? ((fn, ms) => window.setTimeout(fn, ms));
  const cancel = options.cancel ?? ((id) => window.clearTimeout(id));
  let timer: number | null = null;

  const clear = () => {
    if (timer === null) return;
    cancel(timer);
    timer = null;
  };

  return {
    handleClick(detail = 1) {
      if (detail > 1) return;
      clear();
      timer = schedule(() => {
        timer = null;
        options.onClick();
      }, delay);
    },
    handleDblClick() {
      clear();
      options.onDblClick();
    },
    dispose: clear,
  };
}
