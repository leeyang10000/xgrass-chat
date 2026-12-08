import { useState } from "react";
import type { ScheduleRecord } from "../types";
import { formatDateTime } from "../format";
import { Icon } from "../icons";
import { useLocale } from "../lib/locale";

export function ScheduleCard({
  schedule,
  tone = "created",
  occurrenceAt,
}: {
  schedule: ScheduleRecord;
  tone?: "created" | "reminder";
  occurrenceAt?: number | string;
}) {
  const { t } = useLocale();
  const [open, setOpen] = useState(false);
  const frequency =
    tone === "reminder" && occurrenceAt
      ? t("schedule.triggeredAt", { time: formatDateTime(occurrenceAt) })
      : schedule.frequency || t("schedule.custom");

  return (
    <div className="schedule-card" data-tone={tone}>
      <div className="schedule-card-row">
        <span className="schedule-icon">
          <Icon name="clock" size={18} />
        </span>
        <div className="schedule-body">
          {tone === "reminder" ? (
            <span className="reminder-badge">{t("schedule.reminderBadge")}</span>
          ) : null}
          <div className="schedule-title">
            {schedule.title || t("schedule.titleFallback")}
          </div>
          <div className="schedule-frequency">{frequency}</div>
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
        <dt>{t("schedule.detailNext")}</dt>
        <dd>{schedule.nextAt ? formatDateTime(schedule.nextAt) : t("schedule.none")}</dd>
        <dt>{t("schedule.detailRule")}</dt>
        <dd>
          <pre>{schedule.rrule || ""}</pre>
        </dd>
        {schedule.prompt ? (
          <>
            <dt>{t("schedule.detailPrompt")}</dt>
            <dd>{schedule.prompt}</dd>
          </>
        ) : null}
        {schedule.timeZone ? (
          <>
            <dt>{t("schedule.detailTimezone")}</dt>
            <dd>{schedule.timeZone}</dd>
          </>
        ) : null}
      </dl>
    </div>
  );
}
