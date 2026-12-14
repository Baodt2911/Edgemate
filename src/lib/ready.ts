/** After every listener is registered, run the show handler if the dock was shown before them
 *  (a show event sent before the page subscribed is lost). */
export async function whenSubscribed(subs: Promise<unknown>[], isVisible: () => Promise<boolean>, onShown: () => void): Promise<void> {
  await Promise.all(subs);
  if (await isVisible().catch(() => false)) onShown();
}
