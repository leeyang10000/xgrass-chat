import { ChevronLeft, ChevronRight } from "lucide-react";
import { useLocale } from "../lib/locale";
import type { PlayerChromeSettings, PlayerPlaybackMode, PlayerRatio } from "../lib/playerChrome";

export type PlayerSettingsPage = "main" | "more";

export function PlayerSettingsPanel({
  settings,
  page,
  pipActive,
  pipSupported,
  onPage,
  onChange,
  onPip,
}: {
  settings: PlayerChromeSettings;
  page: PlayerSettingsPage;
  pipActive: boolean;
  pipSupported: boolean;
  onPage: (page: PlayerSettingsPage) => void;
  onChange: (patch: Partial<PlayerChromeSettings>) => void;
  onPip: (on: boolean) => void;
}) {
  const { t } = useLocale();
  if (page === "more") {
    return (
      <div className="player-settings-panel is-more" onPointerDown={(event) => event.stopPropagation()}>
        <button type="button" className="player-settings-back" onClick={() => onPage("main")}>
          <ChevronLeft size={14} strokeWidth={1.8} aria-hidden="true" />
          <span>{t("common.back")}</span>
        </button>
        <section className="player-settings-section">
          <h3>{t("player.playbackMode")}</h3>
          <div className="player-settings-chips">
            <Chip
              on={settings.playbackMode === "continue"}
              onClick={() => onChange({ playbackMode: "continue" satisfies PlayerPlaybackMode })}
            >
              {t("player.playbackContinue")}
            </Chip>
            <Chip
              on={settings.playbackMode === "pause"}
              onClick={() => onChange({ playbackMode: "pause" })}
            >
              {t("player.playbackPause")}
            </Chip>
          </div>
        </section>
        <section className="player-settings-section">
          <h3>{t("player.ratio")}</h3>
          <div className="player-settings-chips">
            <Chip on={settings.ratio === "auto"} onClick={() => onChange({ ratio: "auto" satisfies PlayerRatio })}>
              {t("player.ratioAuto")}
            </Chip>
            <Chip on={settings.ratio === "4:3"} onClick={() => onChange({ ratio: "4:3" })}>
              4:3
            </Chip>
            <Chip on={settings.ratio === "16:9"} onClick={() => onChange({ ratio: "16:9" })}>
              16:9
            </Chip>
          </div>
        </section>
        <section className="player-settings-section">
          <h3>{t("player.otherSettings")}</h3>
          <div className="player-settings-checks">
            <CheckRow
              label={t("player.hideBars")}
              checked={settings.hideBars}
              onChange={(hideBars) => onChange({ hideBars })}
            />
            <CheckRow
              label={t("player.lightsOff")}
              checked={settings.lightsOff}
              onChange={(lightsOff) => onChange({ lightsOff })}
            />
            <CheckRow
              label={t("player.nativePip")}
              checked={pipActive}
              disabled={!pipSupported}
              onChange={onPip}
            />
          </div>
        </section>
      </div>
    );
  }

  return (
    <div className="player-settings-panel" onPointerDown={(event) => event.stopPropagation()}>
      <ToggleRow
        label={t("player.mirror")}
        on={settings.mirror}
        onToggle={() => onChange({ mirror: !settings.mirror })}
      />
      <ToggleRow
        label={t("player.loop")}
        on={settings.loop}
        onToggle={() => onChange({ loop: !settings.loop })}
      />
      <ToggleRow
        label={t("player.autoplay")}
        on={settings.autoplay}
        onToggle={() => onChange({ autoplay: !settings.autoplay })}
      />
      <button type="button" className="player-settings-more" onClick={() => onPage("more")}>
        <span>{t("player.moreSettings")}</span>
        <ChevronRight size={16} strokeWidth={1.8} aria-hidden="true" />
      </button>
    </div>
  );
}

function ToggleRow({ label, on, onToggle }: { label: string; on: boolean; onToggle: () => void }) {
  return (
    <button type="button" className="player-settings-row" onClick={onToggle}>
      <span>{label}</span>
      <span className={`player-settings-switch${on ? " is-on" : ""}`} role="switch" aria-checked={on} />
    </button>
  );
}

function Chip({
  on,
  onClick,
  children,
}: {
  on: boolean;
  onClick: () => void;
  children: string;
}) {
  return (
    <button type="button" className={`player-settings-chip${on ? " is-on" : ""}`} aria-pressed={on} onClick={onClick}>
      {children}
    </button>
  );
}

function CheckRow({
  label,
  checked,
  disabled,
  onChange,
}: {
  label: string;
  checked: boolean;
  disabled?: boolean;
  onChange: (next: boolean) => void;
}) {
  return (
    <label className={`player-settings-check${disabled ? " is-disabled" : ""}`}>
      <input
        type="checkbox"
        checked={checked}
        disabled={disabled}
        onChange={(event) => onChange(event.currentTarget.checked)}
      />
      {label}
    </label>
  );
}
