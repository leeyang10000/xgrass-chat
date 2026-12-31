declare module "dplayer" {
  export interface DPlayerVideo {
    url: string;
    pic?: string;
    type?: string;
    customType?: Record<string, (video: HTMLVideoElement, player: DPlayer) => void>;
  }

  export interface DPlayerFullScreen {
    request: (type?: string) => void;
    cancel: (type?: string) => void;
    toggle: (type?: string) => void;
    isFullScreen: (type?: string) => boolean;
  }

  export interface DPlayerOptions {
    container: HTMLElement;
    autoplay?: boolean;
    theme?: string;
    loop?: boolean;
    lang?: string;
    screenshot?: boolean;
    hotkey?: boolean;
    preload?: "none" | "metadata" | "auto";
    volume?: number;
    mutex?: boolean;
    playbackSpeed?: number[];
    video: DPlayerVideo;
    contextmenu?: Array<{
      text: string;
      link?: string;
      click?: (player: DPlayer) => void;
    }>;
  }

  export default class DPlayer {
    constructor(options: DPlayerOptions);
    on(event: string, handler: (...args: unknown[]) => void): void;
    notice(text: string, time?: number, opacity?: number): void;
    destroy(): void;
    video: HTMLVideoElement;
    container: HTMLElement;
    fullScreen: DPlayerFullScreen;
    toggle(): void;
  }
}
