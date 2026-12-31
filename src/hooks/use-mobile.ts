import { useMediaQuery } from "./use-media-query"

/**
 * Abaixo desta largura a barra lateral vira um menu sobre o conteúdo. 980px era a largura mínima antiga da janela:
 * a partir dela o layout com a barra ao lado continua como sempre foi.
 */
export const MOBILE_BREAKPOINT = 980

export function useIsMobile() {
  return useMediaQuery(`(width < ${MOBILE_BREAKPOINT}px)`)
}
