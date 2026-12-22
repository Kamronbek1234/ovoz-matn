#!/usr/bin/env python3
"""How many words the server gets wrong, whether it hears the right language, and how fast it is.

  bench.py SERVER LANGUAGE LIST.tsv [--fixed]

LIST.tsv: one recording a line, "file<TAB>what was said", files next to the list. LANGUAGE is what is spoken in them:
uz, ru or en. The server finds the language by itself; --fixed tells it. API_KEY is read from the environment.
Clips whose text has digits are left out for ru and en: "24" against "twenty four" is no mistake of the ear.
"""
import collections, json, os, pathlib, re, sys, time, unicodedata, urllib.request

CYR = {'а':'a','б':'b','в':'v','г':'g','д':'d','е':'e','ё':'yo','ж':'j','з':'z','и':'i','й':'y','к':'k','л':'l','м':'m','н':'n','о':'o','п':'p','р':'r','с':'s','т':'t','у':'u','ф':'f','х':'x','ц':'ts','ч':'ch','ш':'sh','щ':'sh','ъ':"'",'ы':'i','ь':'','э':'e','ю':'yu','я':'ya','ў':"o'",'қ':'q','ғ':"g'",'ҳ':'h',
       'ö':"o'",'õ':"o'",'ğ':"g'",'ş':'sh','ș':'sh','ç':'ch','ı':'i'}
ONES = ['', 'bir', 'ikki', 'uch', "to'rt", 'besh', 'olti', 'yetti', 'sakkiz', "to'qqiz"]
TENS = ['', "o'n", 'yigirma', "o'ttiz", 'qirq', 'ellik', 'oltmish', 'yetmish', 'sakson', "to'qson"]


def say(n):
    """125 -> yuz yigirma besh"""
    if n == 0: return 'nol'
    out = []
    for size, name in ((10**9, 'milliard'), (10**6, 'million'), (1000, 'ming')):
        if n >= size:
            k, n = divmod(n, size)
            out += ([] if k == 1 and size == 1000 else [say(k)]) + [name]
    if n >= 100:
        k, n = divmod(n, 100)
        out += ([ONES[k]] if k > 1 else []) + ['yuz']
    return ' '.join(x for x in out + [TENS[n // 10], ONES[n % 10]] if x)


def norm(s, lang):
    """One spelling for both texts, so that only real mistakes are counted."""
    s = re.sub("[ʻʼ‘’`´ʹ′]", "'", unicodedata.normalize('NFC', s).lower())
    if lang != 'uz': return re.sub(r"[^\w' ]+|_", ' ', s.replace('ё', 'е').replace("'", '')).split()
    s = ''.join(CYR.get(c, c) for c in s)
    s = re.sub(r'(?<=\d)[ \u00a0.,](?=\d{3}(?!\d))', '', s).replace('%', ' foiz ').replace('$', ' dollar ')
    s = re.sub(r'\d+', lambda m: f' {say(int(m[0])) if len(m[0]) < 13 else m[0]} ', s)
    s = re.sub(r"[^a-z' ]+", ' ', s)
    return re.sub(r"(?<![a-z])'+|'+(?![a-z])", lambda m: "'" if m.start() and s[m.start() - 1] in 'og' else ' ', s).split()


def wrong(a, b):
    row = list(range(len(b) + 1))
    for i, x in enumerate(a, 1):
        last, row[0] = row[0], i
        for j, y in enumerate(b, 1): last, row[j] = row[j], min(row[j] + 1, row[j - 1] + 1, last + (x != y))
    return row[-1]


def main():
    server, lang, path = sys.argv[1:4]
    url = f"{server}/v1/audio/transcriptions?response_format=verbose_json&language={lang if '--fixed' in sys.argv else 'auto'}"
    said = [l.split('\t') for l in pathlib.Path(path).read_text().splitlines() if l]
    if lang != 'uz': said = [x for x in said if not re.search(r'\d', x[1])]
    bad = words = 0; sound = 0.0; heard = collections.Counter(); start = time.time()
    for name, text in said:
        body = (pathlib.Path(path).parent / name).read_bytes()
        req = urllib.request.Request(url, body, {'content-type': 'application/octet-stream', 'authorization': 'Bearer ' + os.environ.get('API_KEY', '')})
        d = json.load(urllib.request.urlopen(req, timeout=300))
        a = norm(text, lang); bad += wrong(a, norm(d['text'], lang)); words += len(a); sound += d['duration']; heard[d['language']] += 1
        if '-v' in sys.argv: print(name, d['language'], '|', text, '|', d['text'])
    print(f"{lang}: {len(said)} clips, {sound / 60:.1f} min, wrong words {100 * bad / words:.1f}%, heard as {dict(heard)}, {sound / (time.time() - start):.0f}x real time")


assert norm("350 000 so'm", 'uz') == norm('uch yuz ellik ming сўм', 'uz') and wrong('abc', 'ac') == 1
if __name__ == '__main__': main()
