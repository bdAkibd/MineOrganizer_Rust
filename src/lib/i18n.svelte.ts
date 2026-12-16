import localesMeta from '../locales/locales.json';

import en from '../locales/en.json';
export const SUPPORTED_LOCALES = Object.keys(localesMeta) as Array<keyof typeof localesMeta>;
export const LOCALE_NAMES = localesMeta as Record<string, string>;

type Dictionary = Record<string, string>;
const english: Dictionary = en;
const loadDictionaries = import.meta.glob<Dictionary>('../locales/*.json', {
  import: 'default',
});

class I18nState {
  currentLocale = $state('en');
  private dictionary = $state.raw<Dictionary>(english);
  private dictionaries = new Map<string, Dictionary>([['en', english]]);

  constructor() {
    if (typeof window === 'undefined') return;
    const saved = localStorage.getItem('mineorganizer_locale');
    const system = navigator.language.replace('-', '_');
    const locale = [saved, system, system.split('_')[0]].find(
      value => value && Object.hasOwn(LOCALE_NAMES, value)
    );
    if (locale) this.selectLocale(locale);
  }

  setLocale(locale: string) {
    if (!Object.hasOwn(LOCALE_NAMES, locale)) return;
    this.selectLocale(locale);
    if (typeof window !== 'undefined') {
      localStorage.setItem('mineorganizer_locale', locale);
    }
  }

  private selectLocale(locale: string) {
    this.currentLocale = locale;
    const cached = this.dictionaries.get(locale);
    this.dictionary = cached ?? english;
    if (cached) return;

    const load = loadDictionaries['../locales/' + locale + '.json'];
    void load().then(dictionary => {
      this.dictionaries.set(locale, dictionary);
      if (this.currentLocale === locale) this.dictionary = dictionary;
    }).catch(error => console.warn('Could not load locale', locale, error));
  }

  t(key: string, params?: Record<string, string | number>): string {
    let template = this.dictionary[key] ?? english[key] ?? key;
    if (params) {
      for (const [k, val] of Object.entries(params)) {
        template = template.replaceAll(`{${k}}`, String(val));
      }
    }
    return template;
  }
}

export const i18n = new I18nState();
export const t = (key: string, params?: Record<string, string | number>) => i18n.t(key, params);

export function issueText(message: string) {
  return message.split('\n').map(line => {
    const [key, ...details] = line.split('|');
    return [t(key), ...details].join(' · ');
  }).join('\n');
}
