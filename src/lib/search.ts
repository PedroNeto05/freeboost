/** Filtro das abas de Apps: trecho do nome ou do fabricante, sem diferenciar maiúsculas no idioma atual. */
export function filterByNameOrPublisher<T extends { name: string; publisher: string }>(
  items: T[],
  query: string,
  locale: string,
): T[] {
  const q = query.trim().toLocaleLowerCase(locale);
  if (!q) return items;
  return items.filter(
    (item) => item.name.toLocaleLowerCase(locale).includes(q) || item.publisher.toLocaleLowerCase(locale).includes(q),
  );
}
