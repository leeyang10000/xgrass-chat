import { useState } from "react";
import { ExternalLink, Puzzle } from "lucide-react";
import type { AppMessageRecord } from "../types";
import { appErrorMessage, findAppLogoRev, isDevApp } from "../apps";
import { BuiltInAppIcon } from "./BuiltInAppIcon";
import { useLocale } from "../lib/locale";
import { Markdown } from "./Markdown";

/**
 * One app-to-lead message attached to an assistant turn. The app icon and name
 * identify the sender; the markdown body is the message itself, never a raw
 * token or local path. "Open" uses the same App-level flow as the Launchpad.
 *
 * Messages carry no logo revision, only `appKey`: the logo is looked up in the
 * loaded app list (`apps`). An app missing from the list keeps its emoji.
 */
export function AppMessageCard({
  message,
  onOpenApp,
  apps,
}: {
  message: AppMessageRecord;
  onOpenApp?: (key: string) => Promise<void>;
  apps?: readonly { key: string; logo?: string | null }[];
}) {
  const { t } = useLocale();
  const logoRev = findAppLogoRev(apps, message.appKey);
  const [opening, setOpening] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const dev = message.appChannel === "dev" || isDevApp({ channel: message.appChannel });
  const body = message.markdown?.trim() ? message.markdown : message.text;
  const open = async () => {
    if (opening) return;
    if (!onOpenApp) {
      setError(t("apps.launchFailed"));
      return;
    }
    setOpening(true);
    setError(null);
    try {
      await onOpenApp(message.appKey);
    } catch (failure) {
      setError(t("apps.openFailed", { message: appErrorMessage(failure) }));
    } finally {
      setOpening(false);
    }
  };
  return (
    <article className="app-message-card" data-channel={message.appChannel}>
      <header className="app-message-head">
        <span className="app-message-icon" aria-hidden="true">
          <BuiltInAppIcon
            app={{ icon: message.appIcon }}
            appKey={message.appKey}
            logo={logoRev}
            variant="card"
            size={16}
            fallback={<Puzzle size={16} strokeWidth={1.75} />}
          />
        </span>
        <span className="app-message-name" title={message.appName}>
          {message.appName}
        </span>
        {dev ? (
          <span className="app-dev-badge" title={t("apps.dev")}>
            {t("apps.dev")}
          </span>
        ) : null}
        <button
          type="button"
          className="app-message-open"
          onClick={() => void open()}
          disabled={opening}
          aria-busy={opening || undefined}
        >
          <ExternalLink size={13} strokeWidth={1.8} aria-hidden="true" />
          <span>{t("apps.open")}</span>
        </button>
      </header>
      <div className="app-message-body">
        <Markdown text={body} textInteractionSource />
      </div>
      {error ? <div className="app-message-error">{error}</div> : null}
    </article>
  );
}
