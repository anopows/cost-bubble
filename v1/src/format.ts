export const esc = (text: string) =>
  text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

export function compact(n: number): string {
  const v = Math.max(0, Math.round(n));
  if (v >= 1_000_000) return `${(v / 1_000_000).toFixed(1)}M`;
  if (v >= 10_000) return `${Math.round(v / 1000)}k`;
  if (v >= 1_000) return `${(v / 1000).toFixed(1)}k`;
  return String(v);
}

export function dollars(v: number): string {
  if (v > 0 && v < 0.01) return '<$0.01';
  return '$' + v.toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 });
}

export const clock = (ts: number) => {
  const d = new Date(ts * 1000);
  return String(d.getHours()).padStart(2, '0') + ':' + String(d.getMinutes()).padStart(2, '0');
};

export const share = (part: number, whole: number) => {
  if (whole <= 0 || part <= 0) return '0%';
  const percent = (100 * part) / whole;
  return percent < 1 ? '<1%' : Math.round(percent) + '%';
};

export const sum = (values: number[]) => values.reduce((a, b) => a + b, 0);

export function duration(seconds: number) {
  const minutes = Math.round(seconds / 60);
  return minutes < 60 ? minutes + ' min' : (minutes / 60).toFixed(minutes % 60 ? 1 : 0) + ' h';
}
