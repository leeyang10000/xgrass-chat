/** Filled 32×32 glyphs that match DPlayer's control-bar icons. */

export function DanmakuToggleIcon({ on }: { on: boolean }) {
  return (
    <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32" aria-hidden="true">
      {on ? (
        <path
          fill="currentColor"
          d="M26.667 5.333H5.334A2.667 2.667 0 0 0 2.667 8v16a2.667 2.667 0 0 0 2.667 2.667h21.333A2.667 2.667 0 0 0 29.333 24V8a2.667 2.667 0 0 0-2.666-2.667zM5.333 16h5.333v2.667H5.333V16zm13.334 8H5.333v-2.667h13.334V24zm8 0h-5.333v-2.667h5.333V24zm0-5.333H13.333V16h13.334v2.667z"
        />
      ) : (
        <>
          <path
            fill="currentColor"
            fillRule="evenodd"
            d="M5.333 5.333h21.334A2.667 2.667 0 0 1 29.333 8v16a2.667 2.667 0 0 1-2.666 2.667H5.333A2.667 2.667 0 0 1 2.667 24V8a2.667 2.667 0 0 1 2.666-2.667zm2.4 2.4v16.534h18.534V7.733H7.733z"
          />
          <path fill="currentColor" d="M5.1 24.3 24.3 5.1l2.6 2.6-19.2 19.2z" />
        </>
      )}
    </svg>
  );
}

export function DanmakuSearchIcon() {
  return (
    <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32" aria-hidden="true">
      <path
        fill="currentColor"
        fillRule="evenodd"
        d="M14 4a10 10 0 1 0 6.32 17.74l5.47 5.47a1.5 1.5 0 0 0 2.12-2.12l-5.47-5.47A10 10 0 0 0 14 4zm0 3a7 7 0 1 1 0 14 7 7 0 0 1 0-14z"
      />
    </svg>
  );
}
