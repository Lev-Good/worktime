import { HDate, HebrewCalendar, flags, type HolidayEvent } from "@hebcal/core";

export type HebrewDay = {
  /** The Hebrew date, e.g. כ״ד כִּסְלֵו תשפ״ז. */
  label: string;
  /** The first holiday that falls on the day, already rendered in Hebrew. */
  holiday: string | null;
  /** Saturday: the week in this app starts on Sunday and ends here. */
  isShabbat: boolean;
};

const cache = new Map<string, HebrewDay | null>();

/// Which event deserves to be the day's headline. hebcal lists a day's events in its own
/// order, so the first one can be a minor fast while the festival it belongs to is second:
/// on 14 Nisan that means "תענית בכורות" instead of "ערב פסח".
const PRIORITY = [
  flags.CHAG,
  flags.CHOL_HAMOED,
  flags.MODERN_HOLIDAY,
  flags.MINOR_HOLIDAY,
  flags.EREV,
  flags.MAJOR_FAST,
  flags.MINOR_FAST,
];

function rank(event: { getFlags: () => number }): number {
  const index = PRIORITY.findIndex((flag) => event.getFlags() & flag);
  return index === -1 ? PRIORITY.length : index;
}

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
      const headline = events.reduce<HolidayEvent | null>(
        (best, event) => (best === null || rank(event) < rank(best) ? event : best),
        null,
      );
      result = {
        label: day.renderGematriya(),
        holiday: headline ? headline.render("he") : null,
        isShabbat: date.getDay() === 6,
      };
    } catch {
      result = null;
    }
  }

  cache.set(key, result);
  return result;
}
