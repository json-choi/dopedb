# 릴리스와 배포

## 앱 릴리스

사용자가 명시적으로 요청했을 때만, `json-choi`가 `main`에서 낸다.

1. `Cargo.toml`의 `workspace.package.version`을 올리고 `cargo check`로 `Cargo.lock`을 맞춘
   뒤 커밋해서 `main`에 올린다. CI의 `build`와 `windows-check`가 통과해야 한다.
2. 깨끗한 `main`에서 초안을 만든다. annotated 태그 `app-vX.Y.Z`를 올리고 GitHub 릴리스
   초안을 연다.

   ```sh
   pnpm release:stable:draft
   ```

3. 태그가 `release` 워크플로를 시작한다. 태그, 버전, 초안을 확인한 뒤 두 설치 파일을
   만드는 단계가 `stable-release` 환경의 승인을 기다린다. 초안, 커밋, CI 결과를 확인하고
   승인한다.
4. 두 파일이 모두 만들어져 초안에 붙으면 릴리스가 공개된다. 하나라도 실패하면 공개되지
   않는다. 마지막 단계가 사이트와 같은 주소로 두 파일을 내려받아 본다.
5. 소개 사이트가 말하는 내용이 달라졌으면 사이트도 함께 배포한다.

| 파일 | 만드는 곳 |
| --- | --- |
| `DopeDB-macos-arm64.dmg` | [`packaging/macos.sh`](../packaging/macos.sh). Apple Silicon만 |
| `DopeDB-windows-x64-setup.exe` | [`packaging/windows.iss`](../packaging/windows.iss) |

- macOS 앱은 Developer ID 서명과 Apple 공증을 통과해야만 공개된다. 서명 없이 내보내는
  길은 없다. 인증서와 키는 `stable-release` 환경의 비밀값에만 있다.
- Windows 설치 파일은 서명하지 않는다. 처음 실행할 때 SmartScreen 경고가 나온다.
- 앱은 스스로 업데이트하지 않는다. 0.8 이하 버전의 자동 업데이트가 찾는 파일도 더는
  만들지 않으므로, 이전 사용자는 직접 내려받아야 한다.
- 사용자용 릴리스 노트는 정식 MVP 전까지 만들지 않는다. 초안에는 내려받기 안내만
  들어간다.
- GitHub Actions는 릴리스를 만들지 못한다. 태그 규칙이 소유자에게만 허용하기 때문이다.
  보호 설정을 끄거나 우회하지 않는다.

이 컴퓨터에서만 쓸 앱은 바로 만들 수 있다.

```sh
packaging/macos.sh   # dist/DopeDB.app, dist/DopeDB-macos-arm64.dmg
```

## 소개 사이트

`main`에 올려도 사이트는 바뀌지 않는다. 배포하려면 `site/`에서 `node deploy.mjs`를 실행한다.
커밋하지 않은 변경이 있거나 로그인한 Cloudflare 계정이 다르면 멈춘다. 새 버전이 트래픽
100%를 받고 `dopedb.dev`가 그 버전으로 답하는 것을 확인한 뒤에 성공으로 끝난다. 빌드가 됐다는
것은 배포 확인이 아니다.

## 종료한 0.8 이하의 서비스

`app.dopedb.dev`와 `identity.dopedb.dev`는 0.8 이하 앱의 팀 워크스페이스 서비스였다.
2026-12-31에 껐다. Worker `dopedb-workspace`, `dopedb-workspace-identity`,
`dopedb-workspace-scheduler`는 종료 안내만 하고, 데이터는 아직 남아 있다.

- 마지막 코드는 커밋 `468c32fd7`의 `workspace-cloud/`, `workspace-scheduler-cloudflare/`에,
  운영 절차는 같은 커밋의 `docs/CLOUDFLARE_OPERATIONS.md`에 있다.
- Worker를 지우면 비밀값도 사라져 되돌릴 수 없다. 그 전에는 이전 버전으로 되돌릴 수 있다.
- 사이트는 데이터를 2027-01-30까지 지운다고 약속한다. D1 `dopedb-workspace`와
  `dopedb-workspace-scheduler`, Neon에 남은 복구 사본이 대상이다. 지우기 전에 소유자의
  승인을 받는다.
- 데이터를 지우면 `site/pages/legal.mjs`에서 보관 중인 데이터에 대한 부분을 지운다.
