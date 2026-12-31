export function DanmakuToggleIcon({ on }: { on: boolean }) {
  return (
    <svg width="18" height="18" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <rect x="3.5" y="5" width="17" height="12.5" rx="2" stroke="currentColor" strokeWidth="1.8" />
      <path d="M8 20h8" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" />
      {on ? (
        <>
          <path d="M7 9.2h7" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" />
          <path d="M7 12.2h10" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" />
          <path d="M7 15.2h5.5" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" />
        </>
      ) : (
        <path d="M5 18.5 19 5.5" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" />
      )}
    </svg>
  );
}
