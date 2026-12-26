import { base64ToBytes, bytesToBase64 } from './bytes';

function sha256(bytes: Uint8Array): Uint8Array {
  const K = new Uint32Array([
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
  ]);
  const H = new Uint32Array([
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
  ]);
  const bitLength = bytes.length * 8;
  const paddedLength = Math.ceil((bytes.length + 9) / 64) * 64;
  const padded = new Uint8Array(paddedLength);
  padded.set(bytes);
  padded[bytes.length] = 0x80;
  const view = new DataView(padded.buffer);
  view.setUint32(paddedLength - 8, Math.floor(bitLength / 0x100000000), false);
  view.setUint32(paddedLength - 4, bitLength >>> 0, false);
  const W = new Uint32Array(64);
  for (let offset = 0; offset < paddedLength; offset += 64) {
    for (let i = 0; i < 16; i++) W[i] = view.getUint32(offset + i * 4, false);
    for (let i = 16; i < 64; i++) {
      const s0 = ((W[i - 15] >>> 7) | (W[i - 15] << 25)) ^ ((W[i - 15] >>> 18) | (W[i - 15] << 14)) ^ (W[i - 15] >>> 3);
      const s1 = ((W[i - 2] >>> 17) | (W[i - 2] << 15)) ^ ((W[i - 2] >>> 19) | (W[i - 2] << 13)) ^ (W[i - 2] >>> 10);
      W[i] = (W[i - 16] + s0 + W[i - 7] + s1) >>> 0;
    }
    let a = H[0];
    let b = H[1];
    let c = H[2];
    let d = H[3];
    let e = H[4];
    let f = H[5];
    let g = H[6];
    let h = H[7];
    for (let i = 0; i < 64; i++) {
      const S1 = ((e >>> 6) | (e << 26)) ^ ((e >>> 11) | (e << 21)) ^ ((e >>> 25) | (e << 7));
      const ch = (e & f) ^ (~e & g);
      const temp1 = (h + S1 + ch + K[i] + W[i]) >>> 0;
      const S0 = ((a >>> 2) | (a << 30)) ^ ((a >>> 13) | (a << 19)) ^ ((a >>> 22) | (a << 10));
      const maj = (a & b) ^ (a & c) ^ (b & c);
      const temp2 = (S0 + maj) >>> 0;
      h = g;
      g = f;
      f = e;
      e = (d + temp1) >>> 0;
      d = c;
      c = b;
      b = a;
      a = (temp1 + temp2) >>> 0;
    }
    H[0] = (H[0] + a) >>> 0;
    H[1] = (H[1] + b) >>> 0;
    H[2] = (H[2] + c) >>> 0;
    H[3] = (H[3] + d) >>> 0;
    H[4] = (H[4] + e) >>> 0;
    H[5] = (H[5] + f) >>> 0;
    H[6] = (H[6] + g) >>> 0;
    H[7] = (H[7] + h) >>> 0;
  }
  const out = new Uint8Array(32);
  const outView = new DataView(out.buffer);
  for (let i = 0; i < 8; i++) outView.setUint32(i * 4, H[i], false);
  return out;
}

export function pemToDer(pem: string): Uint8Array | null {
  const match = /-----BEGIN CERTIFICATE-----([\s\S]+?)-----END CERTIFICATE-----/.exec(pem);
  if (!match) return null;
  try {
    return base64ToBytes(match[1].replace(/\s+/g, ''));
  } catch {
    return null;
  }
}

export function certificateFingerprint(pem: string): string {
  const der = pemToDer(pem);
  if (!der) return '';
  const digest = sha256(der);
  return Array.from(digest)
    .map(byte => byte.toString(16).padStart(2, '0').toUpperCase())
    .join(':');
}

interface DerNode {
  tag: number;
  start: number;
  end: number;
  contentStart: number;
  contentEnd: number;
}

function readNode(bytes: Uint8Array, offset: number): DerNode | null {
  if (offset + 2 > bytes.length) return null;
  const tag = bytes[offset];
  let len = bytes[offset + 1];
  let contentStart = offset + 2;
  if (len & 0x80) {
    const count = len & 0x7f;
    if (count === 0 || count > 4 || offset + 2 + count > bytes.length) return null;
    len = 0;
    for (let i = 0; i < count; i++) len = (len << 8) | bytes[offset + 2 + i];
    contentStart = offset + 2 + count;
  }
  const contentEnd = contentStart + len;
  if (contentEnd > bytes.length) return null;
  return { tag, start: offset, end: contentEnd, contentStart, contentEnd };
}

function decodeOid(bytes: Uint8Array, start: number, end: number): string {
  if (start >= end) return '';
  const first = bytes[start];
  const parts = [Math.floor(first / 40), first % 40];
  let value = 0;
  for (let i = start + 1; i < end; i++) {
    const b = bytes[i];
    value = (value << 7) | (b & 0x7f);
    if (!(b & 0x80)) {
      parts.push(value);
      value = 0;
    }
  }
  return parts.join('.');
}

function decodeString(bytes: Uint8Array, node: DerNode): string {
  const slice = bytes.subarray(node.contentStart, node.contentEnd);
  let out = '';
  if (node.tag === 0x1e) {
    for (let i = 0; i + 1 < slice.length; i += 2) {
      out += String.fromCharCode((slice[i] << 8) | slice[i + 1]);
    }
    return out;
  }
  for (const b of slice) out += String.fromCharCode(b);
  return out;
}

function parseTime(bytes: Uint8Array, node: DerNode): string {
  const raw = decodeString(bytes, node);
  const m = /^(\d{2})(\d{2})(\d{2})(\d{2})(\d{2})(\d{2})?Z$/.exec(raw);
  if (!m) return raw;
  let year = Number(m[1]);
  if (node.tag === 0x17) year += year >= 50 ? 1900 : 2000;
  const iso = `${String(year).padStart(4, '0')}-${m[2]}-${m[3]}T${m[4]}:${m[5]}:${m[6] ?? '00'}Z`;
  return iso;
}

function parseName(bytes: Uint8Array, node: DerNode): { commonName: string; organization: string } {
  let commonName = '';
  let organization = '';
  let offset = node.contentStart;
  while (offset < node.contentEnd) {
    const setNode = readNode(bytes, offset);
    if (!setNode) break;
    let seqOffset = setNode.contentStart;
    while (seqOffset < setNode.contentEnd) {
      const seqNode = readNode(bytes, seqOffset);
      if (!seqNode) break;
      let childOffset = seqNode.contentStart;
      const oidNode = readNode(bytes, childOffset);
      if (!oidNode) break;
      childOffset = oidNode.end;
      const valueNode = readNode(bytes, childOffset);
      if (!valueNode) break;
      const oid = decodeOid(bytes, oidNode.contentStart, oidNode.contentEnd);
      const value = decodeString(bytes, valueNode);
      if (oid === '2.5.4.3') commonName = value;
      if (oid === '2.5.4.10') organization = value;
      seqOffset = seqNode.end;
    }
    offset = setNode.end;
  }
  return { commonName, organization };
}

export interface CertificateInfo {
  subject: string;
  issuer: string;
  validFrom: string;
  validTo: string;
  fingerprint: string;
}

/** Minimal X.509 DER parser for subject/issuer/validity display only. */
export function describeCertificate(pem: string): CertificateInfo {
  const der = pemToDer(pem);
  const fallback: CertificateInfo = {
    subject: '',
    issuer: '',
    validFrom: '',
    validTo: '',
    fingerprint: certificateFingerprint(pem),
  };
  if (!der) return fallback;
  const cert = readNode(der, 0);
  if (!cert) return fallback;
  const tbs = readNode(der, cert.contentStart);
  if (!tbs) return fallback;
  let offset = tbs.contentStart;
  const first = readNode(der, offset);
  if (!first) return fallback;
  if (first.tag === 0xa0) offset = first.end; // explicit version
  // serial
  let node = readNode(der, offset);
  if (!node) return fallback;
  offset = node.end;
  // signature algorithm
  node = readNode(der, offset);
  if (!node) return fallback;
  offset = node.end;
  // issuer
  const issuerNode = readNode(der, offset);
  if (!issuerNode) return fallback;
  const issuer = parseName(der, issuerNode);
  offset = issuerNode.end;
  // validity
  const validityNode = readNode(der, offset);
  if (!validityNode) return fallback;
  const fromNode = readNode(der, validityNode.contentStart);
  const toNode = fromNode ? readNode(der, fromNode.end) : null;
  offset = validityNode.end;
  // subject
  const subjectNode = readNode(der, offset);
  if (!subjectNode) return fallback;
  const subject = parseName(der, subjectNode);
  const formatName = (name: { commonName: string; organization: string }) => {
    const parts = [name.commonName, name.organization].filter(Boolean);
    return parts.join(' · ');
  };
  return {
    subject: formatName(subject),
    issuer: formatName(issuer),
    validFrom: fromNode ? parseTime(der, fromNode) : '',
    validTo: toNode ? parseTime(der, toNode) : '',
    fingerprint: certificateFingerprint(pem),
  };
}

export { bytesToBase64 };
