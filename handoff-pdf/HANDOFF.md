# PDF editor: handoff

UNFINISHED: only the full check rounds are missing; the code of every piece is done. This folder is not to be merged.

Landing order, each contains the ones before and #1650, with main eed9db984 merged in:

- print: 2c7b9700d49744baf1bd34d267d2471112e53693
- shapes: 8bc31c64b67b9220b7443e3f78fd09c5c95965f1
- pictures: 0f7df84f2429724e64b72c7d862ad9841bf401b9
- crop: f4d508a21f78b9b424083b5e41532c3e2d65ed5b
- fields: e1ec7505e59d44dd34f44c68a2f96354b3760908
- password: 1f7c4e46b906be585b8fa4df7da1164beaa0b347
- smaller: 9b16eb94d419ad2bc51e4d4711567f47b2f8151a
- printall: f0b7166c177b2f83a176100b35a442a7096ada45
- rewrap: 0e7732eadbb87762bfe2d0fffbb08009d182caa1

- print is #1744, its round is green. shapes is #1773 and pictures #1782: their PR branches still show the older heads, to be pushed forward to these.
- The others have no PR yet: title and text from pr-<piece>.md, base next-base, draft.
- rnd.sh is one full round (paths are of the machine it ran on), fin.sh reads its result and pub.sh publishes. First run .github/no_live.py: no test may reach the live service.
