// Normalize display whitespace only; storage and evidence matching keep the original text.
export function mailBodyDisplay(body: string): string {
  const lines = body.replace(/\r\n?/g, "\n").split("\n")
  const result: string[] = []
  for (const line of lines) {
    if (line.trim()) result.push(line)
    else if (result.length && result[result.length - 1] !== "") result.push("")
  }
  if (result[result.length - 1] === "") result.pop()
  return result.join("\n")
}
