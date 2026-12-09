import { useState } from "react";
import type { JobEntry } from "../types";
import { formatDateTime } from "../format";
import { Icon } from "../icons";
import { useLocale } from "../lib/locale";

/** Translate a job status, falling back to the raw wire value. */
function statusLabel(status: string, t: (key: string) => string): string {
  const key = `job.status.${status}`;
  const label = t(key);
  return label === key ? status : label;
}

/**
 * One settled background job. Layout mirrors `ScheduleCard` so replay and the
 * live event look identical: a standalone card, never a user bubble.
 */
export function JobCard({ entry }: { entry: JobEntry }) {
  const { t } = useLocale();
  const [open, setOpen] = useState(false);
  const title = entry.label.trim() || entry.jobId;
  const status = statusLabel(entry.status, t);
  const output = entry.output ?? "";
  const subtitle = entry.jobKind ? `${status} · ${entry.jobKind}` : status;

  return (
    <div className="schedule-card job-card" data-tone="job" data-status={entry.status}>
      <div className="schedule-card-row">
        <span className="schedule-icon job-icon">
          <Icon name="terminal" size={18} />
        </span>
        <div className="schedule-body">
          <div className="schedule-title">{title}</div>
          <div className="schedule-frequency">{subtitle}</div>
        </div>
        <button
          type="button"
          className="open-button"
          onClick={() => setOpen((value) => !value)}
        >
          {open ? t("schedule.close") : t("schedule.open")}
        </button>
      </div>

      <dl className="schedule-detail" hidden={!open}>
        <dt>{t("job.detailStatus")}</dt>
        <dd>{status}</dd>
        <dt>{t("job.detailId")}</dt>
        <dd>{entry.jobId}</dd>
        {entry.jobKind ? (
          <>
            <dt>{t("job.detailKind")}</dt>
            <dd>{entry.jobKind}</dd>
          </>
        ) : null}
        <dt>{t("job.detailTime")}</dt>
        <dd>{formatDateTime(entry.timestamp)}</dd>
        <dt>{t("job.detailOutput")}</dt>
        <dd>
          <pre className="job-output">
            {output.trim() ? output : t("job.noOutput")}
          </pre>
        </dd>
      </dl>
    </div>
  );
}
