import { readdirSync } from 'node:fs';

const site = process.env.VITE_SITE_URL || 'https://trykelvin.app';
const key = readdirSync('public').find((f) => /^[0-9a-f]{32}\.txt$/.test(f))?.slice(0, -4);
if (!key) throw new Error('no IndexNow key file in public/');

const sitemap = await fetch(`${site}/sitemap.xml`);
if (!sitemap.ok) throw new Error(`Sitemap returned HTTP ${sitemap.status}`);
const pages = new Set([...(await sitemap.text()).matchAll(/<loc>([^<]+)<\/loc>/g)].map((m) => m[1]));
if (!pages.size) throw new Error('No page URLs in sitemap');
const paths = process.argv.slice(2);
const urlList = paths.length ? [...new Set(paths)].map((path) => site + path) : [...pages];
for (const url of urlList) {
  if (!url.startsWith(site + '/') || !pages.has(url)) throw new Error(`Not a page in the live sitemap: ${url}`);
}
const response = await fetch('https://api.indexnow.org/indexnow', {
  method: 'POST',
  headers: { 'Content-Type': 'application/json; charset=utf-8' },
  body: JSON.stringify({ host: new URL(site).host, key, keyLocation: `${site}/${key}.txt`, urlList }),
});
console.log(`IndexNow ${response.status} for ${urlList.length} URLs: ${urlList.join(' ')}`);
if (!response.ok && response.status !== 202) process.exit(1);
