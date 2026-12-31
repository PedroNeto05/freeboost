/** A translation as it shows on screen: without the `<Trans>` component tags. */
export const plain = (text: string) => text.replace(/<\/?\w+>/g, "");
