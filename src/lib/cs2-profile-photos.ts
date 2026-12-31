const photoFiles = import.meta.glob<string>("../assets/cs2-profiles/*.webp", {
  eager: true,
  query: "?url",
  import: "default",
});

/** URL da foto de exemplo de um perfil de vídeo do CS2, se existir em `src/assets/cs2-profiles/`. */
export function cs2ProfilePhoto(profileId: string): string | undefined {
  return photoFiles[`../assets/cs2-profiles/${profileId}.webp`];
}
