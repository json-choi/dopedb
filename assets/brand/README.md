# 브랜드

아이콘은 궤도다. 통통한 연두색 D가 가운데 있고, 강철 고리가 비스듬히 돌며, 고리 위에 흰 구슬이 하나
있다. D는 DB, 고리는 환경, 구슬은 그 환경 안에서만 움직이는 AI를 뜻한다.

모양과 색, 빛은 모두 [`icon.py`](icon.py)의 숫자다. 다른 원본 파일은 없다.

```sh
/Applications/Blender.app/Contents/MacOS/Blender -b --factory-startup -P assets/brand/icon.py
python3 scripts/icons.py
```

첫 명령은 Blender 5.2로 그림을 `renders`에 만든다. 다시 만들 수 있으므로 git에는 넣지 않는다. 둘째
명령은 그 그림으로 아래 파일을 만들며 macOS의 `iconutil`과 Pillow가 필요하다. 만든 파일은 직접 고치지
않는다.

| 파일 | 쓰는 곳 |
| --- | --- |
| `assets/brand/icon.icns` | macOS 앱. 다른 앱과 크기가 맞도록 둘레에 여백을 둔다 |
| `assets/brand/icon.ico` | Windows 앱과 설치 파일 |
| `assets/brand/icon.png` | 저장소 첫 화면 |
| `site/public/favicon.ico`, `icon.webp`, `apple-touch-icon.png` | 소개 사이트와 브라우저 탭, 홈 화면 |

32픽셀까지는 고리가 굵은 `icon-small`을 쓴다. 가는 고리는 그 크기에서 사라진다.
