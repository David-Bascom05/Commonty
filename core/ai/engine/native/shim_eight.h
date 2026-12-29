#pragma once
#include "whisper.h"

// Opens a Whisper file that has five bits a weight (`five`) with eight. Null for any other file, and for one that is damaged.
whisper_context * ce_whisper_eight(const char * path, whisper_context_params p, int threads, bool & five);
