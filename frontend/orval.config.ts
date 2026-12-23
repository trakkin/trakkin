import { readFileSync, writeFileSync } from "node:fs";
import { defineConfig } from "orval";

const input = "../target/openapi/trakkin.openapi.json";
const target = process.env.TRAKKIN_APP_API_GENERATION_TARGET ?? "./src/lib/api/generated/client.ts";
const contract = JSON.parse(readFileSync(input, "utf-8")) as {
  paths: Record<
    string,
    Record<
      string,
      {
        operationId: string;
        responses: Record<string, { content?: Record<string, unknown> }>;
      }
    >
  >;
};
const path = "#/lib/api/client.ts";
const responseReaders = {
  "": "generatedEmptyFetch",
  "application/x-ndjson": "generatedNdjsonFetch",
  "text/event-stream": "generatedEventStreamFetch",
  "text/plain": "generatedTextFetch",
  "*/*": "generatedBinaryFetch",
} as const;

const operations = Object.fromEntries(
  Object.values(contract.paths).flatMap((methods) =>
    Object.values(methods).flatMap(({ operationId, responses }) => {
      const mediaTypes = new Set(
        Object.entries(responses)
          .filter(([code]) => code.startsWith("2"))
          .flatMap(([, response]) => Object.keys(response.content ?? { "": null })),
      );
      const [mediaType] = mediaTypes;
      if (mediaTypes.size !== 1) throw new Error(`Expected one successful response representation for ${operationId}`);
      if (mediaType === "application/json") return [];
      const name = responseReaders[mediaType as keyof typeof responseReaders];
      if (!name) throw new Error(`Unsupported success media type for ${operationId}: ${mediaType}`);
      return [[operationId, { mutator: { path, name, inferred: true } }]];
    }),
  ),
);

export default defineConfig({
  api: {
    hooks: {
      afterAllFilesWrite: [
        () => {
          const generated = readFileSync(target, "utf-8");
          writeFileSync(
            target,
            generated.replace(/^[ \t]*(?:\/\/[^\r\n]*|\/\*[^*]*(?:\*(?!\/)[^*]*)*\*\/)[ \t]*\r?\n/gm, ""),
          );
        },
        "oxfmt",
      ],
    },
    input: {
      target: input,
      override: {
        transformer: (spec) => {
          for (const name of ["Signed64", "Unsigned64", "HexBytes"]) {
            const schema = spec.components?.schemas?.[name];
            if (typeof schema === "object" && schema !== null) {
              if ("description" in schema) delete schema.description;
              if ("pattern" in schema) delete schema.pattern;
            }
          }
          return spec;
        },
      },
    },
    output: {
      client: "fetch",
      mode: "single",
      override: {
        header: false,
        jsDoc: { filter: () => [] },
        mutator: { path, name: "generatedFetch" },
        operations,
        fetch: {
          includeHttpResponseReturnType: false,
        },
      },
      target,
      urlEncodeParameters: true,
    },
  },
});
