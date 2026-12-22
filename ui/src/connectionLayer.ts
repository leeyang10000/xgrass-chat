/**
 * Pure visibility state for the connection panel layers.
 *
 * Before a chat connection is ready the panel is always a full-screen gate:
 * the overlay state is ignored and any open overlay flag is reset. Once a
 * connection is ready the panel is only an optional dismissible overlay.
 */
export interface ConnectionLayerState {
  connectionsOpen: boolean;
  gate: boolean;
  overlay: boolean;
}

export function connectionLayerState(
  connectionReady: boolean,
  connectionsOpen: boolean,
): ConnectionLayerState {
  if (!connectionReady) {
    return { connectionsOpen: false, gate: true, overlay: false };
  }
  return { connectionsOpen, gate: false, overlay: connectionsOpen };
}

export function connectionsOpenAfterReadyChange(
  connectionReady: boolean,
  previousOpen: boolean,
): boolean {
  return connectionLayerState(connectionReady, previousOpen).connectionsOpen;
}
