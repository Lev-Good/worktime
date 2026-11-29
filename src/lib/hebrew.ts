import { HDate, HebrewCalendar } from "@hebcal/core";

export type HebrewDay = {
  /** The Hebrew date, e.g. כ״ד כִּסְלֵו תשפ״ז. */
  label: string;
  /** The first holiday that falls on the day, already rendered in Hebrew. */
  holiday: string | null;
  /** Saturday: the week in this app starts on Sunday and ends here. */
  isShabbat: boolean;
};

const cache = new Map<string, HebrewDay | null>();

/**
 * The Hebrew date and holiday of one local day.
 *
 * The library is asked for Israeli holidays, so a day marked as a holiday is one the user's
 * calendar actually observes. A date that cannot be parsed returns null instead of throwing,
 * because a calendar is decoration next to the numbers on the same screen.
 */
export function hebrewDay(iso: string): HebrewDay | null {
  const key = iso.slice(0, 10);
  if (cache.has(key)) return cache.get(key) ?? null;

  let result: HebrewDay | null = null;
  const date = new Date(`${key}T12:00:00`);
  if (!Number.isNaN(date.getTime())) {
    try {
      const day = new HDate(date);
      const events = HebrewCalendar.getHolidaysOnDate(day, true) ?? [];
      result = {
        label: day.renderGematriya(),
        holiday: events.length > 0 ? events[0].render("he") : null,
        isShabbat: date.getDay() === 6,
      };
    } catch {
      result = null;
    }
  }

  cache.set(key, result);
  return result;
}
