import React, { useState, useEffect } from 'react';
import { Settings, Clock, BarChart3 } from 'lucide-react';
import { Button } from '../common/Button';
import { Input } from '../common/Input';
import { Toggle } from '../common/Toggle';
import { useConfig } from '../../hooks/useConfig';
import { TranscriptionHistory } from './TranscriptionHistory';
import { UsageStats } from './UsageStats';
import { LanguageSelector } from './LanguageSelector';
import type { AppConfig } from '../../types/config';

type TabType = 'settings' | 'history' | 'stats';

export const ConfigPage: React.FC = () => {
  const { config, saveConfig } = useConfig();
  const [localConfig, setLocalConfig] = useState<AppConfig | null>(null);
  const [isSaving, setIsSaving] = useState(false);
  const [saveMessage, setSaveMessage] = useState('');
  const [activeTab, setActiveTab] = useState<TabType>('settings');

  useEffect(() => {
    document.body.classList.add('config-page');
    return () => {
      document.body.classList.remove('config-page');
    };
  }, []);

  useEffect(() => {
    if (config) {
      setLocalConfig(config);
    }
  }, [config]);

  const handleSave = async () => {
    if (!localConfig) return;

    setIsSaving(true);
    setSaveMessage('');
    try {
      await saveConfig(localConfig);
      setSaveMessage('Configuration saved successfully!');
      setTimeout(() => setSaveMessage(''), 3000);
    } catch (err) {
      setSaveMessage('Failed to save configuration: ' + err);
    } finally {
      setIsSaving(false);
    }
  };

  if (!localConfig) {
    return (
      <div className="min-h-screen bg-gray-50 dark:bg-gray-900 flex items-center justify-center">
        <div className="text-gray-600 dark:text-gray-400">Loading...</div>
      </div>
    );
  }

  const foundry = localConfig.foundry;
  const isCapsLockShortcut = localConfig.hotkey.modifier1 === 'None'
    && !localConfig.hotkey.modifier2 && localConfig.hotkey.key === 'CapsLock';
  const isDefaultShortcut = localConfig.hotkey.modifier1 === 'Ctrl'
    && localConfig.hotkey.modifier2 === 'Shift' && localConfig.hotkey.key === 'Z';

  return (
    <div className="h-screen bg-gray-50 dark:bg-gray-900 flex flex-col" style={{ padding: '40px 48px' }}>
      <div className="max-w-4xl mx-auto w-full flex flex-col flex-1 min-h-0">
        <h1 className="text-3xl font-bold mb-6 text-gray-900 dark:text-white flex-shrink-0">FluxVoice</h1>

        {/* Tab Navigation */}
        <div className="flex gap-1 mb-6 border-b border-gray-200 dark:border-gray-700 flex-shrink-0">
          <button
            onClick={() => setActiveTab('settings')}
            className={`flex items-center gap-2 px-4 py-3 text-sm font-medium transition-colors border-b-2 -mb-px ${
              activeTab === 'settings'
                ? 'border-amber-500 text-amber-600 dark:text-amber-400'
                : 'border-transparent text-gray-500 hover:text-gray-700 dark:text-gray-400 dark:hover:text-gray-200'
            }`}
          >
            <Settings className="w-4 h-4" />
            Settings
          </button>
          <button
            onClick={() => setActiveTab('history')}
            className={`flex items-center gap-2 px-4 py-3 text-sm font-medium transition-colors border-b-2 -mb-px ${
              activeTab === 'history'
                ? 'border-amber-500 text-amber-600 dark:text-amber-400'
                : 'border-transparent text-gray-500 hover:text-gray-700 dark:text-gray-400 dark:hover:text-gray-200'
            }`}
          >
            <Clock className="w-4 h-4" />
            History
          </button>
          <button
            onClick={() => setActiveTab('stats')}
            className={`flex items-center gap-2 px-4 py-3 text-sm font-medium transition-colors border-b-2 -mb-px ${
              activeTab === 'stats'
                ? 'border-amber-500 text-amber-600 dark:text-amber-400'
                : 'border-transparent text-gray-500 hover:text-gray-700 dark:text-gray-400 dark:hover:text-gray-200'
            }`}
          >
            <BarChart3 className="w-4 h-4" />
            Stats
          </button>
        </div>

        {/* Settings Tab */}
        {activeTab === 'settings' && (
          <div className="flex-1 overflow-y-auto min-h-0">
            <div className="space-y-6">
            {/* Azure Settings */}
            <div className="bg-white dark:bg-gray-800 rounded-lg shadow" style={{ padding: '24px 32px' }}>
              <h2 className="text-xl font-semibold mb-4 text-gray-900 dark:text-white">Voice backend</h2>
              <select aria-label="Voice backend" className="w-full p-2 mb-4 rounded border dark:bg-gray-700 dark:text-white"
                value={foundry.enabled ? 'foundry' : 'azure'}
                onChange={e => setLocalConfig({ ...localConfig, foundry: { ...foundry, enabled: e.target.value === 'foundry' } })}>
                <option value="azure">Azure Speech + OpenAI (keys)</option>
                <option value="foundry">Foundry Voice First agent (Microsoft Entra)</option>
              </select>
              {foundry.enabled ? (
                <div className="space-y-4 text-gray-700 dark:text-gray-300">
                  <p className="text-sm">
                    Sign in with Azure CLI (az login). FluxVoice requests Foundry audio storage for
                    each session and saves successful recordings in local History. Verify cloud
                    retention in your Foundry project.
                    No screen hints or subscription keys are sent.
                  </p>
                  {([
                    ['resource', 'Foundry resource name (not a URL)'],
                    ['project', 'Project name'],
                    ['agent', 'Voice agent name'],
                    ['deployment', 'Expected text model deployment (GPT 6 Luna)'],
                    ['transcriptionModel', 'Speech recognition model ID'],
                  ] as const).map(([field, label]) => (
                    <label key={field} className="block text-sm font-medium">
                      {label}
                      <Input value={foundry[field]} onChange={e => setLocalConfig({
                        ...localConfig, foundry: { ...foundry, [field]: e.target.value },
                      })} />
                    </label>
                  ))}
                  <p className="text-sm">Use azure-speech or the exact MAI Transcribe 2 ID confirmed by your Foundry administrator. The agent controls the text model.</p>
                </div>
              ) : (
              <div className="space-y-4">
                <div>
                  <label className="block text-sm font-medium mb-1 text-gray-700 dark:text-gray-300">
                    Speech Service Key
                  </label>
                  <Input
                    type="password"
                    value={localConfig.azure.speechKey}
                    onChange={(e) =>
                      setLocalConfig({
                        ...localConfig,
                        azure: { ...localConfig.azure, speechKey: e.target.value },
                      })
                    }
                    placeholder="Enter your Azure Speech Service key"
                  />
                </div>

                <div>
                  <label className="block text-sm font-medium mb-1 text-gray-700 dark:text-gray-300">
                    Speech Service Region
                  </label>
                  <Input
                    type="text"
                    value={localConfig.azure.speechRegion}
                    onChange={(e) =>
                      setLocalConfig({
                        ...localConfig,
                        azure: { ...localConfig.azure, speechRegion: e.target.value },
                      })
                    }
                    placeholder="e.g., eastus, westus"
                  />
                </div>

                <div>
                  <label className="block text-sm font-medium mb-1 text-gray-700 dark:text-gray-300">
                    OpenAI Endpoint
                  </label>
                  <Input
                    type="text"
                    value={localConfig.azure.openaiEndpoint}
                    onChange={(e) =>
                      setLocalConfig({
                        ...localConfig,
                        azure: { ...localConfig.azure, openaiEndpoint: e.target.value },
                      })
                    }
                    placeholder="https://your-resource.openai.azure.com"
                  />
                </div>

                <div>
                  <label className="block text-sm font-medium mb-1 text-gray-700 dark:text-gray-300">
                    OpenAI API Key
                  </label>
                  <Input
                    type="password"
                    value={localConfig.azure.openaiKey}
                    onChange={(e) =>
                      setLocalConfig({
                        ...localConfig,
                        azure: { ...localConfig.azure, openaiKey: e.target.value },
                      })
                    }
                    placeholder="Enter your Azure OpenAI key"
                  />
                </div>

                <div>
                  <label className="block text-sm font-medium mb-1 text-gray-700 dark:text-gray-300">
                    OpenAI Deployment Name
                  </label>
                  <Input
                    type="text"
                    value={localConfig.azure.openaiDeployment}
                    onChange={(e) =>
                      setLocalConfig({
                        ...localConfig,
                        azure: { ...localConfig.azure, openaiDeployment: e.target.value },
                      })
                    }
                    placeholder="e.g., gpt-4"
                  />
                </div>
              </div>
              )}
            </div>

            {/* General Settings */}
            <div className="bg-white dark:bg-gray-800 rounded-lg shadow" style={{ padding: '24px 32px' }}>
              <h2 className="text-xl font-semibold mb-4 text-gray-900 dark:text-white">General Settings</h2>
              <div className="space-y-4">
                {!foundry.enabled && <div>
                  <label htmlFor="stt-model" className="block text-sm font-medium mb-1 text-gray-700 dark:text-gray-300">
                    Speech-to-Text Model
                  </label>
                  <select
                    id="stt-model"
                    value={localConfig.language.sttModel}
                    onChange={(e) => {
                      const model = e.target.value;
                      if (model === 'fast' || model === 'llmSpeech' || model === 'maiTranscribe2') {
                        setLocalConfig({
                          ...localConfig,
                          language: { ...localConfig.language, sttModel: model },
                        });
                      }
                    }}
                    className="w-full px-3 py-2 bg-white dark:bg-gray-700 border border-gray-300 dark:border-gray-600 rounded-lg text-sm text-gray-900 dark:text-gray-100 focus:outline-none focus:ring-2 focus:ring-amber-500 cursor-pointer"
                  >
                    <option value="fast">Fast STT</option>
                    <option value="llmSpeech">LLM Speech</option>
                    <option value="maiTranscribe2">MAI-Transcribe-2 (Preview)</option>
                  </select>
                  <p className="text-sm text-gray-500 dark:text-gray-400 mt-2">
                    {localConfig.language.sttModel === 'fast'
                      ? 'Standard Azure Fast Transcription using compressed Opus audio.'
                      : localConfig.language.sttModel === 'llmSpeech'
                        ? 'LLM-enhanced transcription using compressed Opus audio. Requires a supported Azure Speech region.'
                        : 'MAI-Transcribe-2 uses 48 kbps mono MP3 audio and supports automatic multilingual detection or one explicit language hint. Requires a supported Azure Speech region.'}
                    {' '}Changes apply to the next recording. Polish and translation settings remain separate.
                  </p>
                </div>}

                <div className="flex items-center justify-between">
                  <div>
                    <label className="block text-sm font-medium text-gray-700 dark:text-gray-300">
                      Post-Processing Mode
                    </label>
                    <p className="text-sm text-gray-500 dark:text-gray-400">
                      Choose how transcribed text is processed after recognition
                    </p>
                  </div>
                  <select
                    value={localConfig.features.postProcessingMode}
                    onChange={(e) =>
                      setLocalConfig({
                        ...localConfig,
                        features: {
                          ...localConfig.features,
                          postProcessingMode: e.target.value as 'none' | 'polish' | 'translate',
                        },
                      })
                    }
                    className="px-3 py-2 bg-white dark:bg-gray-700 border border-gray-300 dark:border-gray-600 rounded-lg text-sm text-gray-900 dark:text-gray-100 focus:outline-none focus:ring-2 focus:ring-amber-500 cursor-pointer"
                  >
                    <option value="none">{foundry.enabled ? 'Dictation' : 'None'}</option>
                    <option value="polish">Polish</option>
                    <option value="translate">Translate</option>
                  </select>
                </div>

                {localConfig.features.postProcessingMode === 'translate' && (
                  <div>
                    <label className="block text-sm font-medium mb-1 text-gray-700 dark:text-gray-300">
                      Translation Target Language
                    </label>
                    <p className="text-sm text-gray-500 dark:text-gray-400 mb-2">
                      Select the language to translate transcribed text into
                    </p>
                    <select
                      value={localConfig.features.translateTargetLanguage}
                      onChange={(e) =>
                        setLocalConfig({
                          ...localConfig,
                          features: {
                            ...localConfig.features,
                            translateTargetLanguage: e.target.value,
                          },
                        })
                      }
                      className="w-full px-3 py-2 bg-white dark:bg-gray-700 border border-gray-300 dark:border-gray-600 rounded-lg text-sm text-gray-900 dark:text-gray-100 focus:outline-none focus:ring-2 focus:ring-amber-500 cursor-pointer"
                    >
                      <option value="English">English</option>
                      <option value="Chinese">Chinese (中文)</option>
                      <option value="Japanese">Japanese (日本語)</option>
                      <option value="Korean">Korean (한국어)</option>
                      <option value="Spanish">Spanish (Español)</option>
                      <option value="French">French (Français)</option>
                      <option value="German">German (Deutsch)</option>
                      <option value="Portuguese">Portuguese (Português)</option>
                      <option value="Italian">Italian (Italiano)</option>
                      <option value="Russian">Russian (Русский)</option>
                      <option value="Arabic">Arabic (العربية)</option>
                      <option value="Hindi">Hindi (हिन्दी)</option>
                      <option value="Thai">Thai (ไทย)</option>
                      <option value="Vietnamese">Vietnamese (Tiếng Việt)</option>
                      <option value="Indonesian">Indonesian (Bahasa Indonesia)</option>
                      <option value="Turkish">Turkish (Türkçe)</option>
                      <option value="Dutch">Dutch (Nederlands)</option>
                      <option value="Polish">Polish (Polski)</option>
                      <option value="Swedish">Swedish (Svenska)</option>
                      <option value="Ukrainian">Ukrainian (Українська)</option>
                    </select>
                  </div>
                )}

                <div className="flex items-center justify-between">
                  <div>
                    <label className="block text-sm font-medium text-gray-700 dark:text-gray-300">
                      Auto-Insert Text
                    </label>
                    <p className="text-sm text-gray-500 dark:text-gray-400">
                      Automatically insert text into active window
                    </p>
                  </div>
                  <Toggle
                    checked={localConfig.features.autoInsertEnabled}
                    onChange={(checked) =>
                      setLocalConfig({
                        ...localConfig,
                        features: { ...localConfig.features, autoInsertEnabled: checked },
                      })
                    }
                  />
                </div>

                {!foundry.enabled && <>
                <div className="flex items-center justify-between gap-4">
                  <div>
                    <label className="block text-sm font-medium text-gray-700 dark:text-gray-300">
                      Screen Phrase Hints (Windows)
                    </label>
                    <p className="text-sm text-gray-500 dark:text-gray-400">
                      Read accessible text from the active window when recording starts.
                      Extracted words and phrases are sent to Azure Speech to improve recognition.
                      Password controls are excluded, but other visible text may be sensitive.
                    </p>
                  </div>
                  <Toggle
                    checked={localConfig.features.screenPhraseHintsEnabled}
                    onChange={(checked) =>
                      setLocalConfig({
                        ...localConfig,
                        features: { ...localConfig.features, screenPhraseHintsEnabled: checked },
                      })
                    }
                  />
                </div>

                <div>
                  <label className="block text-sm font-medium mb-1 text-gray-700 dark:text-gray-300">
                    Speech Languages
                  </label>
                  <div className="flex items-center justify-between mb-2">
                    <p className="text-sm text-gray-500 dark:text-gray-400">
                      {localConfig.language.multilingual
                        ? 'Multilingual mode: auto-detects and transcribes across languages continuously.'
                        : 'Select one or more languages for speech recognition. Multiple languages enable auto-detection.'}
                    </p>
                    <div className="flex items-center gap-2 ml-4 flex-shrink-0">
                      <span className="text-sm text-gray-600 dark:text-gray-400">Multilingual</span>
                      <Toggle
                        checked={localConfig.language.multilingual}
                        onChange={(checked) =>
                          setLocalConfig({
                            ...localConfig,
                            language: { ...localConfig.language, multilingual: checked },
                          })
                        }
                      />
                    </div>
                  </div>
                  {localConfig.language.multilingual && (
                    <div className="px-3 py-2 bg-blue-50 dark:bg-blue-900/20 border border-blue-200 dark:border-blue-800 rounded-lg text-sm text-blue-700 dark:text-blue-300 mb-2">
                      {localConfig.language.sttModel === 'fast'
                        ? 'Supported: de-DE, en-AU, en-CA, en-GB, en-IN, en-US, es-ES, es-MX, fr-CA, fr-FR, it-IT, ja-JP, ko-KR, zh-CN'
                        : localConfig.language.sttModel === 'llmSpeech'
                          ? 'LLM Speech automatically detects supported input languages, including mixed-language speech.'
                          : 'MAI-Transcribe-2 automatically detects 60 supported languages, including code switching.'}
                    </div>
                  )}
                  {!localConfig.language.multilingual && (
                    <LanguageSelector
                      selectedLanguages={localConfig.language.speechLanguages}
                      singleSelect={localConfig.language.sttModel === 'maiTranscribe2'}
                    onChange={(languages) =>
                      setLocalConfig({
                        ...localConfig,
                        language: { ...localConfig.language, speechLanguages: languages },
                      })
                    }
                  />
                  )}
                  {!localConfig.language.multilingual && localConfig.language.sttModel === 'maiTranscribe2' && (
                    <p className="text-sm text-amber-600 dark:text-amber-400 mt-2">
                      Select one language hint, or enable Multilingual to recognize multiple languages automatically.
                    </p>
                  )}
                </div>

                </>}
                <div>
                  <label htmlFor="recording-shortcut" className="block text-sm font-medium mb-1 text-gray-700 dark:text-gray-300">
                    Recording Shortcut
                  </label>
                  <select
                    id="recording-shortcut"
                    value={isCapsLockShortcut ? 'capsLock' : isDefaultShortcut ? 'default' : 'custom'}
                    onChange={(e) =>
                      setLocalConfig({
                        ...localConfig,
                        hotkey: e.target.value === 'capsLock'
                          ? { modifier1: 'None', key: 'CapsLock' }
                          : { modifier1: 'Ctrl', modifier2: 'Shift', key: 'Z' },
                      })
                    }
                    className="w-full px-3 py-2 mb-2 bg-white dark:bg-gray-700 border border-gray-300 dark:border-gray-600 rounded-lg text-sm text-gray-900 dark:text-gray-100 focus:outline-none focus:ring-2 focus:ring-amber-500 cursor-pointer"
                  >
                    <option value="capsLock">Caps Lock (Windows, hold to record)</option>
                    <option value="default">Ctrl + Shift + Z (hold to record)</option>
                    {!isCapsLockShortcut && !isDefaultShortcut
                      && <option value="custom" disabled>Current custom shortcut</option>}
                  </select>
                  <div className="px-4 py-2 bg-gray-100 dark:bg-gray-700 rounded-lg font-mono text-sm">
                    {[localConfig.hotkey.modifier1, localConfig.hotkey.modifier2, localConfig.hotkey.key]
                      .filter((key) => key && key !== 'None')
                      .join(' + ')}
                  </div>
                  <p className="text-sm text-gray-500 dark:text-gray-400 mt-1">
                    Hold to record, release to transcribe. Changes apply when you save.
                    {isCapsLockShortcut && ' Caps Lock will not toggle capitalization while this shortcut is active. Its existing on/off state is preserved.'}
                  </p>
                </div>
              </div>
            </div>
          </div>

          {/* Save Button */}
          <div className="flex justify-end gap-4 mt-12 pt-8 border-t border-gray-200 dark:border-gray-700">
            {saveMessage && (
              <div
                className={`px-4 py-2 rounded-lg ${
                  saveMessage.includes('success')
                    ? 'bg-green-100 text-green-700'
                    : 'bg-red-100 text-red-700'
                }`}
              >
                {saveMessage}
              </div>
            )}
            <Button onClick={handleSave} disabled={isSaving}>
              {isSaving ? 'Saving...' : 'Save Configuration'}
            </Button>
          </div>
          </div>
        )}

        {/* History Tab */}
        {activeTab === 'history' && (
          <div className="flex-1 flex flex-col min-h-0">
            <TranscriptionHistory />
          </div>
        )}

        {/* Stats Tab */}
        {activeTab === 'stats' && (
          <div className="flex-1 overflow-y-auto min-h-0">
            <UsageStats />
          </div>
        )}
      </div>
    </div>
  );
};
