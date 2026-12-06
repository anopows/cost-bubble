export interface HudAppearance {
  theme: 'auto' | 'light' | 'dark';
  opaque: boolean;
}

const systemDark = window.matchMedia('(prefers-color-scheme: dark)');
let theme: HudAppearance['theme'] = 'auto';

function applyTheme(): void {
  document.documentElement.dataset.theme = theme === 'auto'
    ? (systemDark.matches ? 'dark' : 'light')
    : theme;
}

systemDark.addEventListener('change', applyTheme);
applyTheme();

export function applyAppearance(appearance: HudAppearance): void {
  theme = appearance.theme;
  applyTheme();
  document.documentElement.toggleAttribute('data-opaque', appearance.opaque);
}
