const get = (id) => document.getElementById(id);
const share = get('share');
const analyze = get('analyze');
const upload = get('upload');
const auto = get('auto');
const voice = get('voice');
const video = get('video');
const status = get('status');
const context = get('context');
const canvas = document.createElement('canvas');
const painter = canvas.getContext('2d', { alpha: false });
const period = 18_000;
let stream;
let pendingShare = false;
let activeRequest;
let timer;
let previousTip = '';
let previousAutoFrame = '';
let lastStarted = 0;

function setStatus(message, isError = false) {
  status.textContent = message;
  status.dataset.error = String(isError);
}

function updateControls() {
  share.disabled = pendingShare;
  share.textContent = stream ? 'Stop sharing' : 'Share game tab';
  analyze.disabled = !stream || Boolean(activeRequest);
  auto.disabled = !stream;
  upload.disabled = Boolean(activeRequest);
}

function displayTip(answer, capturedAt) {
  if (!answer.move.trim() && answer.kind === 'observe') return false;
  get('move').textContent = answer.move;
  get('why').textContent = answer.why;
  get('watch').textContent = answer.watch;
  get('explanation').hidden = !answer.why && !answer.watch;
  get('reason').hidden = !answer.why;
  get('condition').hidden = !answer.watch;
  get('time').dateTime = capturedAt.toISOString();
  get('time').textContent = capturedAt.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit', second: '2-digit' });

  if (answer.kind === 'decision') {
    const recentEnough = Date.now() - capturedAt.getTime() < 25_000;
    if (voice.checked && recentEnough && answer.move !== previousTip && 'speechSynthesis' in window) {
      speechSynthesis.cancel();
      const utterance = new SpeechSynthesisUtterance(answer.move + '. ' + answer.why);
      utterance.rate = 1.08;
      speechSynthesis.speak(utterance);
    }
    previousTip = answer.move;
  }
  return true;
}

function stopSharing() {
  clearTimeout(timer);
  activeRequest?.abort();
  for (const track of stream?.getTracks() || []) track.stop();
  stream = undefined;
  video.srcObject = null;
  get('preview').hidden = true;
  auto.checked = false;
  previousTip = '';
  previousAutoFrame = '';
  if ('speechSynthesis' in window) speechSynthesis.cancel();
  updateControls();
  setStatus('Sharing ended. The last tip is still available.');
}

function encodeFrame(source, width, height) {
  const scale = Math.min(1, 1800 / Math.max(width, height));
  canvas.width = Math.max(1, Math.round(width * scale));
  canvas.height = Math.max(1, Math.round(height * scale));
  painter.drawImage(source, 0, 0, canvas.width, canvas.height);
  return canvas.toDataURL('image/jpeg', 0.87);
}

function scheduleAuto(delay = Math.max(0, period - (Date.now() - lastStarted))) {
  clearTimeout(timer);
  if (stream && auto.checked && !activeRequest) {
    timer = setTimeout(() => capture('auto'), delay);
  }
}

async function requestTip(frame, mode) {
  if (activeRequest) return;
  if (mode === 'auto' && frame === previousAutoFrame) {
    scheduleAuto(period);
    return;
  }
  clearTimeout(timer);
  const controller = new AbortController();
  activeRequest = controller;
  if (mode === 'auto') previousAutoFrame = frame;
  const capturedAt = new Date();
  lastStarted = capturedAt.getTime();
  updateControls();
  setStatus('Reading the frame…');

  try {
    const result = await fetch('/analyze', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      signal: controller.signal,
      body: JSON.stringify({ frame, context: context.value, previous: previousTip, mode }),
    });
    const answer = await result.json();
    if (controller.signal.aborted) return;
    if (!result.ok) throw new Error(answer.error);
    const displayed = displayTip(answer, capturedAt);
    const age = Math.round((Date.now() - capturedAt.getTime()) / 1000);
    if (!displayed) setStatus('No new tip from that frame.');
    else if (age >= 25) setStatus('This tip is from an earlier frame. Check the current board.');
    else setStatus(auto.checked ? 'Watching for the next decision.' : 'Frame analyzed.');
  } catch (error) {
    if (!controller.signal.aborted) {
      auto.checked = false;
      previousAutoFrame = '';
      setStatus(error.message || 'The coach could not read the frame.', true);
    }
  } finally {
    if (activeRequest === controller) activeRequest = undefined;
    updateControls();
    scheduleAuto();
  }
}

function capture(mode) {
  if (!stream || activeRequest) return;
  if (video.readyState < 2 || !video.videoWidth) {
    setStatus('Waiting for the shared tab to show a frame.');
    if (mode === 'auto') scheduleAuto(1_500);
    return;
  }
  requestTip(encodeFrame(video, video.videoWidth, video.videoHeight), mode);
}

share.addEventListener('click', async () => {
  if (stream) return stopSharing();
  if (!navigator.mediaDevices?.getDisplayMedia) {
    return setStatus('Tab sharing needs a supported desktop browser. Open this page in Chrome or use a screenshot.', true);
  }
  pendingShare = true;
  updateControls();
  try {
    const selected = await navigator.mediaDevices.getDisplayMedia({
      audio: false,
      video: { frameRate: { ideal: 4, max: 8 }, displaySurface: 'browser' },
      preferCurrentTab: false,
      selfBrowserSurface: 'exclude',
      surfaceSwitching: 'exclude',
      monitorTypeSurfaces: 'exclude',
    });
    const track = selected.getVideoTracks()[0];
    if (track.getSettings().displaySurface && track.getSettings().displaySurface !== 'browser') {
      selected.getTracks().forEach((candidate) => candidate.stop());
      return setStatus('Choose the game from the Chrome Tab list.', true);
    }
    stream = selected;
    track.addEventListener('ended', () => {
      if (stream === selected) stopSharing();
    }, { once: true });
    video.srcObject = selected;
    get('preview').hidden = false;
    await video.play();
    setStatus('Game tab shared. Analyze now or turn on Auto-coach.');
  } catch (error) {
    if (stream) stopSharing();
    setStatus(error.name === 'NotAllowedError' ? 'Tab sharing was canceled or blocked.' : 'The game tab could not be opened.', true);
  } finally {
    pendingShare = false;
    updateControls();
  }
});

analyze.addEventListener('click', () => capture('manual'));
auto.addEventListener('change', () => {
  if (auto.checked) {
    previousAutoFrame = '';
    scheduleAuto(0);
  } else {
    clearTimeout(timer);
    setStatus(activeRequest ? 'Finishing this frame. Auto-coach is off.' : 'Auto-coach is off.');
  }
});
voice.addEventListener('change', () => {
  if (!voice.checked && 'speechSynthesis' in window) speechSynthesis.cancel();
});
upload.addEventListener('change', async () => {
  const file = upload.files[0];
  upload.value = '';
  if (!file || activeRequest) return;
  try {
    const image = await createImageBitmap(file);
    try {
      await requestTip(encodeFrame(image, image.width, image.height), 'manual');
    } finally {
      image.close();
    }
  } catch {
    setStatus('Choose a readable JPEG, PNG or WebP screenshot.', true);
  }
});
window.addEventListener('pagehide', () => {
  if (stream) stopSharing();
  else activeRequest?.abort();
});
