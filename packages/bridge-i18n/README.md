# Bridge localization

English is the canonical interface copy. Supported locales are en, zh-Hans, uk, ru, de, fr and it, matching the landing. Catalogs contain written, adapted translations; no translation service runs in the app.

## Editing copy

1. Keep existing semantic message IDs stable when changing English wording. Add context for new IDs, especially ambiguous actions, safety consequences and financial states.
2. Update all seven src/locales catalogs. Preserve exact model/product IDs, currencies, dates, access/charge limitations and ICU argument names. Translate complete sentences, not English suffixes. Use ICU plural/select for grammar.
3. Run npm run locales:generate, then npm run locales:check. The generator validates identical keys, nonempty values, ICU syntax and argument sets, and emits the typed MessageArguments, precompiled ASTs and native tray/menu subset.
4. Prefer t(id, values) at display boundaries and deferred callbacks for retained controls. bindText/withText/bindAttribute update owned text in place. Do not bind editable input values or rebuild a view on a language change. Unknown custom/provider metadata and user/server content stay original. ownedLabel is a legacy adapter exclusively for explicit repository-owned labels, never a general DOM translation function.
5. Use Intl with currentLocale() for display formatting. Keep numeric input/API storage canonical; HTML number inputs already provide locale-aware native entry. Never parse formatted display amounts back into financial requests.

## Copy conventions

Use familiar, concise native interface language. Keep marketing friendly and conversational; make errors and financial states precise. Differentiate Switch (provider/model routing), fork (new conversation retaining history), archive (retain history outside the list), sign out and quit. “Unknown” is never zero, an estimate is never a final charge, and a missing reply never proves failure. BYOK, API, Codex, Shtabium, protocol names and transport IDs remain recognizable. Russian and Ukrainian use their own plural forms; Chinese uses natural counters; German, French and Italian sentences may reorder arguments freely.

Support messages, filenames, announcements and arbitrary remote labels are not automatically translated. Known typed helper errors receive localized guidance without changing their raw codes/messages. System default resolves ordered BCP47 preferences and scripts; Hant does not fall back to Hans. Native language.json plus a separate revision is authoritative; localStorage is only a cache. Local changes never set the native Codex document language.

## Checks and limits

Run the package TypeScript check and test script for locale resolution, ICU formatting, retained DOM state and lost-write reconciliation. UI tests cover changing Language in an edited Settings form. The Rust module has a focused persistence/revision test. Build-time parser aliasing keeps the ICU parser out of shipped browser bundles; the existing injection size gate still owns the actual limit.

Windows/macOS compilation, packaged bundle size, real Desktop behavior and visual review are separate owner checks. Catalog validation proves structure and executable grammar, not independent native-speaker review of every sentence.
