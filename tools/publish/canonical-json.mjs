import { createHash } from 'node:crypto';

const MAX_SAFE_INTEGER = 9007199254740991;

const SMALLEST_PLAIN_MAGNITUDE = 1e-6;

const LARGEST_PLAIN_MAGNITUDE = 1e21;

export class CanonicalError extends Error {
  constructor(message, path) {
    super(`${path}: ${message}`);
    this.name = 'CanonicalError';
    this.path = path;
  }
}

const BLOCKS = [
  ['cells', 'cells'],
  ['runners', 'runner'],
  ['measurements', 'measurement'],
];

export function digestedKeys() {
  return BLOCKS.map(([, key]) => key);
}

export function canonicalJson(value) {
  return write(value, '$');
}

export function digestOf(value) {
  return `sha256:${createHash('sha256').update(canonicalJson(value), 'utf8').digest('hex')}`;
}

export function documentEvidence(doc) {
  if (doc === null || typeof doc !== 'object' || Array.isArray(doc)) return doc;
  const out = { ...doc };
  delete out.integrity;
  delete out.combinedAt;
  return out;
}

export function computeDigests(doc) {
  const [cells, runners, measurements] = BLOCKS.map(([, key]) =>
    digestOf(doc?.[key] === undefined ? null : doc[key]),
  );
  return { cells, runners, measurements, document: digestOf(documentEvidence(doc)) };
}

function write(value, path) {
  if (value === null) return 'null';
  switch (typeof value) {
    case 'boolean':
      return value ? 'true' : 'false';
    case 'number':
      return number(value, path);
    case 'string':
      return JSON.stringify(value);
    case 'object':
      break;
    default:
      throw new CanonicalError(`cannot canonicalise a ${typeof value}`, path);
  }
  if (Array.isArray(value)) {
    return `[${value.map((item, i) => write(item, `${path}[${i}]`)).join(',')}]`;
  }
  const keys = Object.keys(value);
  for (const key of keys) {
    // eslint-disable-next-line no-control-regex
    if (!/^[\x00-\x7F]*$/.test(key)) {
      throw new CanonicalError(
        `the key ${JSON.stringify(key)} is not ASCII, and JavaScript and Rust do not agree ` +
          'about where it sorts, so its digest would depend on which language computed it',
        path,
      );
    }
  }
  keys.sort();
  return `{${keys
    .map((key) => `${JSON.stringify(key)}:${write(value[key], `${path}.${key}`)}`)
    .join(',')}}`;
}

function number(v, path) {
  if (!Number.isFinite(v)) {
    throw new CanonicalError(
      'is NaN or an infinity; JSON.stringify would write null here and lose the fact that a ' +
        'measurement went wrong',
      path,
    );
  }
  if (Number.isInteger(v)) {
    if (Math.abs(v) > MAX_SAFE_INTEGER) {
      throw new CanonicalError(
        `${v} is beyond 2^53-1, so JavaScript cannot hold it exactly and the two languages ` +
          'would digest different values while both believing they read the file correctly',
        path,
      );
    }
    return Object.is(v, -0) ? '0' : String(v);
  }
  const magnitude = Math.abs(v);
  if (magnitude >= LARGEST_PLAIN_MAGNITUDE || magnitude < SMALLEST_PLAIN_MAGNITUDE) {
    throw new CanonicalError(
      `${v} falls outside plain decimal notation, where JavaScript writes an exponent and Rust ` +
        'writes the digits out in full; a benchmark document has no business carrying it',
      path,
    );
  }
  const shortest = String(v);
  const digits = shortest.replace('-', '').replace('.', '').replace(/^0+/, '').length;
  const rounded = v.toPrecision(digits);
  return !rounded.includes('e') && Number(rounded) === v ? rounded : shortest;
}
