export interface SseFrame {
  event: string;
  data: string;
  id: string;
}

/**
 * Incremental SSE parser aligned with contracts/v1/sse.json. Operates on raw
 * UTF-8 bytes so a multi-byte code point split across network chunks is never
 * corrupted. Handles CRLF/LF/CR split across chunks, comments/heartbeats,
 * multi-line data and event/id fields.
 */
export class SseParser {
  private remaining: number[] = [];
  private line = '';
  private eventName = '';
  private dataLines: string[] = [];
  private lastId = '';
  private pendingCr = false;

  push(chunk: Uint8Array): SseFrame[] {
    if (!chunk.length) return [];
    const frames: SseFrame[] = [];
    let text = '';
    const bytes = this.remaining.length
      ? this.remaining.concat(Array.from(chunk))
      : Array.from(chunk);
    this.remaining = [];
    let index = 0;
    while (index < bytes.length) {
      const b = bytes[index] & 0xff;
      let need = 1;
      if (b >= 0xc0 && b <= 0xdf) need = 2;
      else if (b >= 0xe0 && b <= 0xef) need = 3;
      else if (b >= 0xf0 && b <= 0xf7) need = 4;
      if (index + need > bytes.length) break;
      if (need === 1) {
        text += String.fromCharCode(b);
      } else if (need === 2 && b >= 0xc2) {
        const b1 = bytes[index + 1];
        if ((b1 & 0xc0) !== 0x80) {
          text += '\uFFFD';
          index += 1;
          continue;
        }
        text += String.fromCharCode(((b & 0x1f) << 6) | (b1 & 0x3f));
      } else if (need === 3) {
        const b1 = bytes[index + 1];
        const b2 = bytes[index + 2];
        if ((b1 & 0xc0) !== 0x80 || (b2 & 0xc0) !== 0x80) {
          text += '\uFFFD';
          index += 1;
          continue;
        }
        const cp = ((b & 0x0f) << 12) | ((b1 & 0x3f) << 6) | (b2 & 0x3f);
        if (cp >= 0xd800 && cp <= 0xdfff) {
          text += '\uFFFD';
        } else {
          text += String.fromCharCode(cp);
        }
      } else if (need === 4) {
        const b1 = bytes[index + 1];
        const b2 = bytes[index + 2];
        const b3 = bytes[index + 3];
        if ((b1 & 0xc0) !== 0x80 || (b2 & 0xc0) !== 0x80 || (b3 & 0xc0) !== 0x80) {
          text += '\uFFFD';
          index += 1;
          continue;
        }
        const cp =
          ((b & 0x07) << 18) |
          ((b1 & 0x3f) << 12) |
          ((b2 & 0x3f) << 6) |
          (b3 & 0x3f);
        if (cp < 0x10000 || cp > 0x10ffff) {
          text += '\uFFFD';
        } else {
          const offset = cp - 0x10000;
          text += String.fromCharCode(0xd800 + (offset >> 10), 0xdc00 + (offset & 0x3ff));
        }
      } else {
        text += '\uFFFD';
        index += 1;
        continue;
      }
      index += need;
    }
    if (index < bytes.length) this.remaining = bytes.slice(index);
    this.processText(text, frames);
    return frames;
  }

  finish(): SseFrame[] {
    const frames: SseFrame[] = [];
    if (this.remaining.length) {
      const bytes = this.remaining;
      this.remaining = [];
      // Flush incomplete sequence with replacement characters.
      frames.push(...this.push(Uint8Array.from(bytes.map(() => 0xef))));
    }
    if (this.line.length) {
      this.handleLine(this.line, frames);
      this.line = '';
    }
    this.dispatch(frames);
    this.pendingCr = false;
    return frames;
  }

  private processText(text: string, frames: SseFrame[]) {
    let i = 0;
    while (i < text.length) {
      const ch = text[i];
      if (this.pendingCr) {
        this.pendingCr = false;
        if (ch === '\n') {
          i += 1;
          continue;
        }
      }
      if (ch === '\n') {
        this.handleLine(this.line, frames);
        this.line = '';
      } else if (ch === '\r') {
        this.handleLine(this.line, frames);
        this.line = '';
        this.pendingCr = true;
      } else {
        this.line += ch;
      }
      i += 1;
    }
  }

  private handleLine(line: string, frames: SseFrame[]) {
    if (line === '') {
      this.dispatch(frames);
      return;
    }
    if (line.startsWith(':')) return;
    const colon = line.indexOf(':');
    let field: string;
    let value: string;
    if (colon === -1) {
      field = line;
      value = '';
    } else {
      field = line.slice(0, colon);
      value = line.slice(colon + 1);
      if (value.startsWith(' ')) value = value.slice(1);
    }
    if (field === 'data') this.dataLines.push(value);
    else if (field === 'event') this.eventName = value;
    else if (field === 'id') {
      if (!value.includes('\u0000')) this.lastId = value;
    }
  }

  private dispatch(frames: SseFrame[]) {
    if (this.dataLines.length) {
      frames.push({
        event: this.eventName || 'message',
        data: this.dataLines.join('\n'),
        id: this.lastId,
      });
    }
    this.eventName = '';
    this.dataLines = [];
  }
}
