#!/usr/bin/env node
// Checks a running server with the recordings in samples/. Usage: [API_KEY=…] node scripts/check.mjs http://127.0.0.1:8300
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';

const server = process.argv[2] ?? 'http://127.0.0.1:8300', key = process.env.API_KEY ?? '';
const sound = (name) => readFileSync(new URL(`../samples/${name}.ogg`, import.meta.url));
const auth = { authorization: `Bearer ${key}` };
const url = `${server}/v1/audio/transcriptions`;
const bare = (body, query = '', headers = auth) => fetch(url + query, { method: 'POST', body, headers: { 'content-type': 'audio/ogg', ...headers } });
const form = (name, fields = {}) => {
	const f = new FormData();
	f.set('file', new Blob([sound(name)]), `${name}.ogg`);
	for (const [k, v] of Object.entries(fields)) f.set(k, v);
	return fetch(url, { method: 'POST', body: f, headers: auth });
};
const code = async (r, status, name) => { assert.equal(r.status, status); assert.equal((await r.json()).error.code, name); };

const checks = {
	async 'finds each language'() {
		for (const l of ['uz', 'ru', 'en']) {
			const d = await (await form(l, { model: 'whisper-1' })).json();
			assert.equal(d.language, l); assert.ok(d.text.length > 20, d.text); console.log(`    ${l}: ${d.text}`);
		}
	},
	async 'three languages in one recording'() {
		const d = await (await form('mixed', { response_format: 'verbose_json' })).json();
		assert.deepEqual(d.languages.map((x) => x.language), ['uz', 'ru', 'en']);
		assert.equal(d.languages[0].start, 0); assert.equal(d.languages.at(-1).end, d.duration);
		assert.ok(d.words.every((w, i) => w.end >= w.start && (!i || w.start >= d.words[i - 1].start - 0.05)), 'times go forward');
		assert.equal(d.segments.map((s) => s.text).join(' '), d.text);
	},
	async 'scripts of Uzbek'() {
		const read = async (script) => (await (await bare(sound('uz'), `?script=${script}`)).json()).text;
		assert.match(await read('cyrillic'), /[а-я]{4}/); assert.doesNotMatch(await read('latin'), /[şçöğа-я]/i);
	},
	async 'formats'() {
		assert.match(await (await form('uz', { response_format: 'srt' })).text(), /^1\n00:00:\d\d,\d{3} --> /);
		assert.match(await (await form('uz', { response_format: 'vtt' })).text(), /^WEBVTT\n\n00:/);
		const t = await form('uz', { response_format: 'text' }); assert.match(t.headers.get('content-type'), /^text\/plain/);
	},
	async 'refusals'() {
		await code(await bare('this is no sound'), 400, 'not_sound'); await code(await bare(''), 400, 'no_file');
		await code(await bare(sound('uz'), '?language=fr'), 400, 'bad_language'); await code(await bare(sound('uz'), '?beam=99'), 400, 'bad_beam');
		await code(await form('uz', { response_format: 'xml' }), 400, 'bad_format');
		if (key) { await code(await bare(sound('uz'), '', { authorization: 'Bearer nope' }), 401, 'invalid_api_key'); await code(await bare(sound('uz'), '', {}), 401, 'invalid_api_key'); }
	},
	async 'silence has no words'() {
		const n = 16000 * 3, wav = Buffer.alloc(44 + n * 2);
		wav.write('RIFF'); wav.writeUInt32LE(36 + n * 2, 4); wav.write('WAVEfmt ', 8); wav.writeUInt32LE(16, 16); wav.writeUInt16LE(1, 20); wav.writeUInt16LE(1, 22);
		wav.writeUInt32LE(16000, 24); wav.writeUInt32LE(32000, 28); wav.writeUInt16LE(2, 32); wav.writeUInt16LE(16, 34); wav.write('data', 36); wav.writeUInt32LE(n * 2, 40);
		assert.deepEqual(await (await bare(wav)).json(), { text: '', language: null });
	},
	async 'live text'() {
		for (const [name, language] of [['ru', 'auto'], ['uz', 'uz']]) {
			const { said, types } = await live(name, { key, language });
			assert.equal(types.at(-1), 'done'); assert.ok(types.includes('partial'), 'text while speaking'); assert.ok(said.text.length > 20); assert.equal(said.language ?? language, name);
		}
		assert.deepEqual((await live('uz', { key, language: 'fr' })).types, ['error']);
		if (key) assert.deepEqual((await live('uz', { key: 'nope' })).types, ['error']);
	},
};

function live(name, hello) {
	const pcm = execFileSync('ffmpeg', ['-v', 'error', '-i', new URL(`../samples/${name}.ogg`, import.meta.url).pathname, '-ac', '1', '-ar', '16000', '-f', 's16le', '-']);
	return new Promise((ok, no) => {
		const ws = new WebSocket(server.replace(/^http/, 'ws') + '/v1/live'), types = [], said = { text: '' };
		ws.onerror = () => no(new Error('websocket')); ws.onclose = () => ok({ types, said });
		ws.onopen = async () => {
			ws.send(JSON.stringify(hello));
			for (let i = 0; i < pcm.length && ws.readyState === 1; i += 6400) { ws.send(pcm.subarray(i, i + 6400)); await new Promise((r) => setTimeout(r, 20)); } // ten times faster than speech
			if (ws.readyState === 1) ws.send('stop');
		};
		ws.onmessage = (e) => { const m = JSON.parse(e.data); types.push(m.type); if (m.type === 'final') said.text += m.text; if (m.type === 'language') said.language = m.language; };
	});
}

let bad = 0;
for (const [name, check] of Object.entries(checks)) try { await check(); console.log('ok  ', name); } catch (e) { bad++; console.log('FAIL', name, '\n    ', e.message); }
process.exit(bad ? 1 : 0);
