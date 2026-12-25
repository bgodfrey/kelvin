export function comparisonPath(editor: string): string {
  return `/compare/${editor.toLowerCase().replaceAll(' ', '-')}/`;
}
