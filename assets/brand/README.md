# 브랜드

[`dopedb-icon.svg`](dopedb-icon.svg)가 하나뿐인 원본이다. 좁은 D와 기울어진 고리, 앞쪽의 점, 배경
`#151a16`과 표시 `#ccf36b`를 그대로 지킨다. 나머지는 모두 여기서 만든다.

```sh
python3 scripts/icons.py
```

macOS의 `iconutil`, Pillow 12.2.0, 사이트의 패키지(`pnpm --dir site install`)가 필요하다. 만든 파일은
직접 고치지 않는다.

| 파일 | 쓰는 곳 |
| --- | --- |
| `assets/brand/icon.icns` | macOS 앱. 다른 앱과 크기가 맞도록 둘레에 여백을 둔다 |
| `assets/brand/icon.ico` | Windows 앱과 설치 파일 |
| `site/public/favicon.svg`, `favicon.ico`, `apple-touch-icon.png` | 소개 사이트 |
| `site/public/share-ko.png`, `share-en.png` | 링크를 공유할 때 나오는 그림 |
