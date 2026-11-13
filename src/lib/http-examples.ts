import { t } from "./i18n"
// A copied request keeps its ID for retries; opening another example starts a new intent.
const shellQuote = (value: string) => `'${value.replaceAll("'", "'\\''")}'`

export function httpSpeechExample(
  baseUrl: string,
  token: string,
  requestId: string
) {
  return [
    `curl --fail-with-body ${shellQuote(`${baseUrl}/v1/speak`)} \\`,
    `  -H ${shellQuote(`Authorization: Bearer ${token}`)} \\`,
    `  -H ${shellQuote(`Idempotency-Key: ${requestId}`)} \\`,
    `  -H 'Content-Type: application/json' \\`,
    `  --data ${shellQuote(JSON.stringify({ text: t("代码已经整理完成了"), ttl_seconds: 3600 }))}`,
  ].join("\n")
}
