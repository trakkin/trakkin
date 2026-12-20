"use client";

import { useStaticSearch } from "fumadocs-core/search/client";
import {
  SearchDialog,
  SearchDialogClose,
  SearchDialogContent,
  SearchDialogHeader,
  SearchDialogIcon,
  SearchDialogInput,
  SearchDialogList,
  SearchDialogOverlay,
  type SharedProps,
} from "fumadocs-ui/components/dialog/search";
import { RootProvider } from "fumadocs-ui/provider/next";
import { useParams } from "next/navigation";
import type { ReactNode } from "react";
import { basePath } from "@/lib/site";

export function Provider({ children }: { children: ReactNode }) {
  return (
    <RootProvider theme={{ defaultTheme: "dark" }} search={{ SearchDialog: StaticSearch }}>
      {children}
    </RootProvider>
  );
}

function StaticSearch(props: SharedProps) {
  const { slug } = useParams<{ slug?: string[] }>();
  const search = useStaticSearch({
    from: `${basePath}/search.json`,
    tag: slug?.[0],
  });

  return (
    <SearchDialog {...search} {...props}>
      <SearchDialogOverlay />
      <SearchDialogContent>
        <SearchDialogHeader>
          <SearchDialogIcon />
          <SearchDialogInput />
          <SearchDialogClose />
        </SearchDialogHeader>
        <SearchDialogList />
      </SearchDialogContent>
    </SearchDialog>
  );
}
