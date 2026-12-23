import favicon from "@trakkin/brand/main/icon.svg";
import { Provider } from "@/components/provider";
import { siteName, tagline } from "@/lib/site";
import "./global.css";

export const metadata = { title: siteName, description: tagline, icons: { icon: favicon.src } };

export default function RootLayout({ children }: LayoutProps<"/">) {
  return (
    <html lang="en" suppressHydrationWarning>
      <body className="flex min-h-screen flex-col antialiased">
        <Provider>{children}</Provider>
      </body>
    </html>
  );
}
