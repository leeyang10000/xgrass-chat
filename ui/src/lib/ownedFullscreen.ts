export type WindowFullscreenApi = {
  isFullscreen: () => Promise<boolean>;
  setFullscreen: (on: boolean) => Promise<void>;
};

export type OwnedFullscreen = {
  isActive: () => boolean;
  enter: () => Promise<boolean>;
  exit: () => Promise<void>;
  toggle: () => Promise<boolean>;
  dispose: () => Promise<void>;
  syncFromWindow: () => Promise<void>;
};

/**
 * Player-owned OS fullscreen. If the window was already fullscreen, layout
 * still expands but `setFullscreen(false)` is not called on exit.
 */
export function createOwnedFullscreen(options: {
  enabled: boolean;
  windowApi: WindowFullscreenApi;
  onChange?: (active: boolean) => void;
}): OwnedFullscreen {
  let active = false;
  let owned = false;
  const emit = () => options.onChange?.(active);

  const enter = async () => {
    if (!options.enabled) return false;
    if (active) return true;
    let was = false;
    try {
      was = await options.windowApi.isFullscreen();
    } catch {
      was = false;
    }
    if (!was) {
      try {
        await options.windowApi.setFullscreen(true);
        owned = true;
      } catch {
        owned = false;
        active = false;
        emit();
        return false;
      }
    } else {
      owned = false;
    }
    active = true;
    emit();
    return true;
  };

  const exit = async () => {
    if (!active && !owned) return;
    active = false;
    if (owned) {
      owned = false;
      try {
        await options.windowApi.setFullscreen(false);
      } catch {
        /* keep layout restored even if the OS call fails */
      }
    }
    emit();
  };

  return {
    isActive: () => active,
    enter,
    exit,
    async toggle() {
      if (active) {
        await exit();
        return false;
      }
      return enter();
    },
    async dispose() {
      await exit();
    },
    async syncFromWindow() {
      if (!active || !options.enabled) return;
      try {
        if (await options.windowApi.isFullscreen()) return;
      } catch {
        return;
      }
      owned = false;
      active = false;
      emit();
    },
  };
}
