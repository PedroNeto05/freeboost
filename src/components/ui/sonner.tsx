import { Toaster as Sonner, type ToasterProps } from "sonner"
import { CircleCheckIcon, InfoIcon, TriangleAlertIcon, OctagonXIcon } from "lucide-react"
import { useTranslation } from "react-i18next"
import { useColorScheme } from "@/lib/theme"

const Toaster = ({ ...props }: ToasterProps) => {
  const colorScheme = useColorScheme()
  const { t } = useTranslation("common")
  return (
    <Sonner
      theme={colorScheme}
      className="toaster group"
      expand
      closeButton
      visibleToasts={Infinity}
      swipeDirections={[]}
      containerAriaLabel={t("notices.label")}
      icons={{
        success: <CircleCheckIcon className="size-4 text-success" />,
        info: <InfoIcon className="size-4" />,
        warning: <TriangleAlertIcon className="size-4 text-warning" />,
        error: <OctagonXIcon className="size-4 text-destructive" />,
      }}
      style={
        {
          "--normal-bg": "var(--popover)",
          "--normal-text": "var(--popover-foreground)",
          "--normal-border": "var(--border)",
          "--border-radius": "var(--radius)",
        } as React.CSSProperties
      }
      toastOptions={{
        closeButtonAriaLabel: t("notices.close"),
        classNames: {
          toast: "cn-toast",
        },
      }}
      {...props}
    />
  )
}

export { Toaster }
