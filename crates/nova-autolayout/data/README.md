# Lexicons of nova-autolayout

`LANG.words` and `LANG.tri` are made by `build.py` from the 50k word
frequency lists of [FrequencyWords](https://github.com/hermitdave/FrequencyWords)
(`content/2018/{en,ru,uk}/*_50k.txt`, MIT, built from OpenSubtitles):

```
python3 -I build.py en en_50k.txt
python3 -I build.py ru ru_50k.txt
python3 -I build.py uk uk_50k.txt
```

`LANG.extra` adds words the lists lack (a developer's English, Russian IT
slang) as everyday words. The formats are described at the top of
`build.py`.
