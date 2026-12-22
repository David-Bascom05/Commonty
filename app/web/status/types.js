// Generated from core/status (cargo test -p commonty-status); not edited by hand
export const BEAT_SECS = 120;
export const GRACE_SECS = 90;
export const WINDOW_MINUTES = 5;
export const ENOUGH = 20;
export const SOME_FAILING = 10;
export const FAILING = 50;
export const SLOW = 25;
export const ORDER = [
  "sign-in",
  "files",
  "photos",
  "movies",
  "mail",
  "git",
  "network",
  "computers",
  "website",
  "notifications",
  "status"
];
export const SERVICES = {
  "computers": {
    "errors": {
      "boxes-disputed": {
        "ops": [
          "connect"
        ],
        "state": "slow"
      },
      "compute-stopped": {
        "ops": [
          "start",
          "connect"
        ],
        "state": "down"
      },
      "database-unreachable": {
        "ops": [
          "start"
        ],
        "state": "down"
      },
      "too-few-boxes": {
        "ops": [
          "start"
        ],
        "state": "down"
      }
    },
    "group": "own",
    "name": "Computers and games",
    "ops": {
      "connect": [
        "Reaching computers and game servers",
        "is"
      ],
      "start": [
        "Starting computers and game servers",
        "is"
      ]
    }
  },
  "files": {
    "errors": {
      "boxes-disputed": {
        "ops": [
          "upload",
          "download"
        ],
        "state": "slow"
      },
      "check-piece-failed": {
        "ops": [
          "upload",
          "download"
        ],
        "state": "down"
      },
      "database-unreachable": {
        "ops": [
          "upload",
          "download"
        ],
        "state": "down"
      },
      "storage-full": {
        "ops": [
          "upload"
        ],
        "state": "down"
      },
      "too-few-boxes": {
        "ops": [
          "upload",
          "download"
        ],
        "state": "down"
      }
    },
    "group": "own",
    "name": "Files",
    "ops": {
      "download": [
        "Downloads",
        "are"
      ],
      "upload": [
        "Uploads",
        "are"
      ]
    }
  },
  "git": {
    "errors": {
      "database-unreachable": {
        "ops": [
          "fetch",
          "push"
        ],
        "state": "down"
      },
      "repository-unreachable": {
        "ops": [
          "fetch",
          "push"
        ],
        "state": "down"
      }
    },
    "group": "own",
    "name": "Git",
    "ops": {
      "fetch": [
        "Fetching code",
        "is"
      ],
      "push": [
        "Pushing code",
        "is"
      ]
    }
  },
  "mail": {
    "errors": {
      "database-unreachable": {
        "ops": [
          "send",
          "receive"
        ],
        "state": "down"
      }
    },
    "group": "own",
    "name": "Mail",
    "ops": {
      "receive": [
        "Receiving mail",
        "is"
      ],
      "send": [
        "Sending mail",
        "is"
      ]
    }
  },
  "movies": {
    "errors": {
      "boxes-disputed": {
        "ops": [
          "play",
          "download"
        ],
        "state": "slow"
      },
      "check-piece-failed": {
        "ops": [
          "play",
          "download"
        ],
        "state": "down"
      },
      "film-service-stopped": {
        "ops": [
          "play"
        ],
        "state": "down"
      },
      "too-few-boxes": {
        "ops": [
          "play",
          "download"
        ],
        "state": "down"
      }
    },
    "group": "own",
    "name": "Movies",
    "ops": {
      "download": [
        "Film downloads",
        "are"
      ],
      "play": [
        "Playing films",
        "is"
      ]
    }
  },
  "network": {
    "errors": {
      "boxes-disputed": {
        "ops": [
          "connect"
        ],
        "state": "slow"
      },
      "database-unreachable": {
        "ops": [
          "connect"
        ],
        "state": "down"
      },
      "too-few-boxes": {
        "ops": [
          "connect"
        ],
        "state": "down"
      }
    },
    "group": "commonty",
    "name": "App network",
    "ops": {
      "connect": [
        "Connecting your devices",
        "is"
      ]
    }
  },
  "notifications": {
    "errors": {
      "database-unreachable": {
        "ops": [
          "deliver"
        ],
        "state": "down"
      }
    },
    "group": "commonty",
    "name": "Notifications",
    "ops": {
      "deliver": [
        "Notifications",
        "are"
      ]
    }
  },
  "photos": {
    "errors": {
      "boxes-disputed": {
        "ops": [
          "upload",
          "view"
        ],
        "state": "slow"
      },
      "check-piece-failed": {
        "ops": [
          "upload",
          "view"
        ],
        "state": "down"
      },
      "database-unreachable": {
        "ops": [
          "upload",
          "view"
        ],
        "state": "down"
      },
      "storage-full": {
        "ops": [
          "upload"
        ],
        "state": "down"
      },
      "too-few-boxes": {
        "ops": [
          "upload",
          "view"
        ],
        "state": "down"
      }
    },
    "group": "own",
    "name": "Photos",
    "ops": {
      "upload": [
        "Uploads",
        "are"
      ],
      "view": [
        "Viewing photos",
        "is"
      ]
    }
  },
  "sign-in": {
    "errors": {
      "database-unreachable": {
        "ops": [
          "sign-in",
          "account-changes"
        ],
        "state": "down"
      },
      "signing-failed": {
        "ops": [
          "sign-in",
          "account-changes"
        ],
        "state": "down"
      }
    },
    "group": "commonty",
    "name": "Sign-in",
    "ops": {
      "account-changes": [
        "Account changes",
        "are"
      ],
      "sign-in": [
        "Signing in",
        "is"
      ]
    }
  },
  "status": {
    "errors": {
      "collector-stopped": {
        "ops": [
          "listen"
        ],
        "state": "down"
      }
    },
    "group": "commonty",
    "name": "Status page",
    "ops": {
      "listen": [
        "Status updates",
        "are"
      ]
    }
  },
  "website": {
    "errors": {
      "page-missing": {
        "ops": [
          "pages"
        ],
        "state": "down"
      },
      "release-index-unreachable": {
        "ops": [
          "download"
        ],
        "state": "down"
      }
    },
    "group": "commonty",
    "name": "Website and downloads",
    "ops": {
      "download": [
        "Downloads and updates",
        "are"
      ],
      "pages": [
        "The website",
        "is"
      ]
    }
  }
};
